use rusqlite::Connection;
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::PathBuf,
    process::{Command, Output},
    sync::atomic::{AtomicUsize, Ordering},
};
struct Sandbox(PathBuf);
impl Sandbox {
    fn new() -> Self {
        static ID: AtomicUsize = AtomicUsize::new(0);
        let root = std::env::temp_dir().join(format!(
            "cmdloom-{}-{}",
            std::process::id(),
            ID.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&root).unwrap();
        for name in ["npm", "pnpm", "docker", "lsof", "yarn", "bun", "make"] {
            std::os::unix::fs::symlink("/bin/sh", root.join(name)).unwrap();
        }
        Self(root.canonicalize().unwrap())
    }
    fn cli(&self) -> Command {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_cmdloom"));
        cmd.current_dir(&self.0)
            .env("CMDLOOM_HOME", self.0.join("data"))
            .env("CMDLOOM_SESSION", "a")
            .env_remove("CMDLOOM_SKIP")
            .env("PATH", format!("{}:/usr/bin:/bin", self.0.display()));
        cmd
    }
    fn run(&self, args: &[&str]) -> String {
        let Output {
            status,
            stdout,
            stderr,
        } = self.cli().args(args).output().unwrap();
        assert!(
            status.success(),
            "{args:?} {}",
            String::from_utf8_lossy(&stderr)
        );
        String::from_utf8(stdout).unwrap()
    }
    fn record(&self, cmd: &str) {
        self.run(&["record", "--command", cmd, "--exit-code", "0"]);
    }
    fn db(&self) -> Connection {
        Connection::open(self.0.join("data/history.db")).unwrap()
    }
    fn count(&self) -> i64 {
        self.db()
            .query_row("SELECT count(*) FROM events", [], |r| r.get(0))
            .unwrap()
    }
}
impl Drop for Sandbox {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap()
    }
}
#[test]
fn discovery_refresh_and_filter() {
    let s = Sandbox::new();
    for (pm, script, expected) in [
        ("npm", "test", "npm test"),
        ("npm", "dev", "npm run dev"),
        ("pnpm", "dev", "pnpm dev"),
        ("yarn", "build", "yarn build"),
        ("bun", "dev", "bun run dev"),
        ("pnpm", "start:dev", "pnpm run start:dev"),
        ("other", "dev", ""),
        ("npm", "dev;whoami", ""),
        ("npm", "deploy", ""),
        ("npm", "--bad", ""),
    ] {
        fs::write(
            s.0.join("package.json"),
            format!(r#"{{"packageManager":"{pm}@1","scripts":{{"{script}":"echo ok"}}}}"#),
        )
        .unwrap();
        assert_eq!(s.run(&["suggest", "--inline"]).trim(), expected);
    }
    fs::write(s.0.join("Makefile"), "check:\n\techo test\n").unwrap();
    fs::write(s.0.join("compose.yaml"), "services: {}").unwrap();
    assert!(s.run(&["suggest"]).contains("make check"));
    assert_eq!(
        s.run(&["suggest", "--inline", "do"]).trim(),
        "docker compose ps"
    );
}
#[test]
fn privacy_control_retention() {
    let s = Sandbox::new();
    s.run(&["pause"]);
    s.record("echo paused");
    s.run(&["resume"]);
    fs::write(s.0.join("data/config.json"),r#"{"retention_events":2,"excluded_patterns":["echo private*"],"excluded_dirs":["blocked"]}"#).unwrap();
    fs::create_dir(s.0.join("blocked")).unwrap();
    s.run(&[
        "record",
        "--command",
        "echo secret",
        "--exit-code",
        "0",
        "--cwd",
        "blocked",
    ]);
    for cmd in [
        " echo skip",
        "env",
        "echo privatefoo",
        "curl --token fakefake",
        "echo ghp_fakefake",
        "cat .env",
    ] {
        s.record(cmd)
    }
    s.run(&["status"]);
    assert_eq!(s.count(), 0);
    for cmd in ["echo one", "echo two", "echo three"] {
        s.record(cmd)
    }
    assert_eq!(s.count(), 2);
    assert_eq!(
        fs::metadata(s.0.join("data/history.db"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o600
    );
    s.run(&["disable"]);
    assert_eq!(s.run(&["suggest", "--json"]).trim(), "[]");
    s.run(&["enable"]);
    assert!(s.run(&["suggest"]).contains("echo three"));
    s.run(&["clear"]);
    assert_eq!(s.count(), 0);
}
#[test]
fn one_time_import_and_risk() {
    let s = Sandbox::new();
    fs::write(
        s.0.join("hist"),
        "echo hello\n echo skip\nrm -rf /\nsudo make\necho hello; rm -rf /\ncat ./missing\n",
    )
    .unwrap();
    s.run(&["import", "hist"]);
    s.run(&["import", "hist"]);
    assert_eq!(s.count(), 5);
    assert_eq!(s.run(&["suggest", "--inline", "e"]).trim(), "echo hello");
    for p in ["r", "s", "c", ""] {
        assert_eq!(s.run(&["suggest", "--inline", p]), "")
    }
}
#[test]
fn capture_and_missing_output() {
    let s = Sandbox::new();
    fs::write(
        s.0.join("fail"),
        "echo hello; echo API_KEY=fake >&2; echo EADDRINUSE :::3000 >&2; exit 7",
    )
    .unwrap();
    let out = s
        .cli()
        .args(["capture", "--", "sh", "fail"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(7));
    assert_eq!(out.stdout, b"hello\n");
    assert!(out.stderr.starts_with(b"API_KEY=fake"));
    let excerpt: String = s
        .db()
        .query_row("SELECT output_excerpt FROM events", [], |r| r.get(0))
        .unwrap();
    assert!(!excerpt.contains("fake"));
    assert!(s.run(&["suggest"]).contains("iTCP:3000"));
    assert!(!s.run(&["suggest", "--session", "b"]).contains("iTCP"));
    s.record("echo ok");
    s.run(&["record", "--command", "false", "--exit-code", "1"]);
    assert!(s.run(&["suggest"]).contains("output unavailable"));
    let out = s
        .cli()
        .args(["capture", "--", "sh", "-c", "kill -TERM $$"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(143));
}
#[test]
fn sessions_and_transition() {
    let s = Sandbox::new();
    let mut children: Vec<_> = (0..8)
        .map(|i| {
            s.cli()
                .args([
                    "record",
                    "--command",
                    "echo parallel",
                    "--exit-code",
                    "0",
                    "--session",
                    &i.to_string(),
                ])
                .spawn()
                .unwrap()
        })
        .collect();
    for child in &mut children {
        assert!(child.wait().unwrap().success())
    }
    assert_eq!(s.count(), 8);
    assert_eq!(
        s.db()
            .query_row("SELECT count(previous_event_id) FROM events", [], |r| r
                .get::<_, i64>(0))
            .unwrap(),
        0
    );
    for cmd in ["pwd", "echo learned", "echo other", "pwd"] {
        s.record(cmd)
    }
    assert_eq!(
        s.run(&["suggest", "--inline", "echo"]).trim(),
        "echo learned"
    );
}
