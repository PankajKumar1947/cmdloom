use serde::{Deserialize, Serialize};
use std::{
    env, fs,
    io::Read,
    os::unix::fs::PermissionsExt,
    path::Path,
    process::{Command, Stdio},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

pub fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
}
pub fn available(name: &str) -> bool {
    env::split_paths(&env::var_os("PATH").unwrap_or_default()).any(|p| {
        fs::metadata(p.join(name)).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    })
}

#[derive(Default, Serialize, Deserialize)]
pub struct Git {
    pub root: Option<String>,
    pub branch: Option<String>,
    pub summary: Option<String>,
}
impl Git {
    pub fn probe(cwd: &Path) -> Self {
        let Some(root) = cwd.ancestors().find(|p| p.join(".git").exists()) else {
            return Self::default();
        };
        let mut info = Self {
            root: Some(root.display().to_string()),
            ..Self::default()
        };
        let Ok(mut child) = Command::new("git")
            .current_dir(root)
            .args([
                "--no-optional-locks",
                "-c",
                "core.fsmonitor=false",
                "status",
                "--porcelain=v1",
                "--branch",
                "--untracked-files=no",
                "--ignore-submodules=all",
                "--no-ahead-behind",
            ])
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .stdout(Stdio::piped())
            .spawn()
        else {
            return info;
        };
        let start = Instant::now();
        let mut pipe = child.stdout.take().unwrap();
        // Drain concurrently so a large diff cannot fill the pipe.
        let reader = std::thread::spawn(move || {
            let mut bytes = Vec::new();
            let _ = pipe.by_ref().take(65536).read_to_end(&mut bytes);
            bytes
        });
        loop {
            match child.try_wait() {
                Ok(Some(status)) if status.success() => break,
                Ok(None) if start.elapsed() < Duration::from_millis(20) => {
                    std::thread::sleep(Duration::from_millis(1))
                }
                _ => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return info;
                }
            }
        }
        let bytes = reader.join().unwrap_or_default();
        let output = String::from_utf8_lossy(&bytes);
        let mut lines = output.lines();
        if let Some(header) = lines.next().and_then(|s| s.strip_prefix("## ")) {
            let branch = header
                .trim_start_matches("No commits yet on ")
                .split("...")
                .next()
                .unwrap_or("");
            if !branch.starts_with("HEAD ") && crate::safety::redact(branch) == branch {
                info.branch = Some(branch.into())
            }
        }
        let mut staged = false;
        let mut dirty = false;
        for line in lines {
            staged |= !line.starts_with(' ');
            dirty |= line.as_bytes().get(1) != Some(&b' ');
        }
        info.summary = Some(
            match (staged, dirty) {
                (true, true) => "staged modified",
                (true, false) => "staged",
                (false, true) => "modified",
                _ => "clean",
            }
            .into(),
        );
        info
    }
}
