use crate::{
    Result,
    context::{Git, now},
};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::Value;
use std::{
    fs,
    io::Read,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
};
pub const GIT_TTL_MS: i64 = 1500;
const FILES: &[&str] = &[
    "package.json",
    "pnpm-lock.yaml",
    "pnpm-workspace.yaml",
    "yarn.lock",
    "bun.lock",
    "bun.lockb",
    "package-lock.json",
    "npm-shrinkwrap.json",
    "turbo.json",
    "Makefile",
    "compose.yml",
    "compose.yaml",
    "docker-compose.yml",
    "docker-compose.yaml",
];
fn read(p: &Path) -> Option<String> {
    let mut s = String::new();
    fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(p)
        .ok()?
        .take(524289)
        .read_to_string(&mut s)
        .ok()?;
    (s.len() <= 524288).then_some(s)
}
use std::os::unix::fs::OpenOptionsExt;
fn valid(s: &str) -> bool {
    s.as_bytes().first().is_some_and(u8::is_ascii_alphanumeric)
        && s.len() < 128
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_-:.".contains(&b))
}
fn parse(files: &[(PathBuf, &str)], cwd: &Path) -> Vec<String> {
    let mut out = vec![];
    let mut scripts = None;
    let mut manager = None;
    let mut lock = None;
    for (path, name) in files {
        match *name {
            "package.json" => {
                let json = read(path)
                    .and_then(|s| serde_json::from_str::<Value>(&s).ok())
                    .unwrap_or_default();
                if scripts.is_none() {
                    scripts = Some(json["scripts"].as_object().cloned().unwrap_or_default())
                }
                if manager.is_none() {
                    manager = json["packageManager"]
                        .as_str()
                        .map(|v| v.split('@').next().unwrap().to_owned())
                }
            }
            "Makefile" if path.parent() == Some(cwd) => {
                if let Some(s) = read(path) {
                    for target in s
                        .lines()
                        .filter_map(|l| l.split_once(':').map(|v| v.0))
                        .filter(|t| valid(t))
                        .take(128)
                    {
                        out.push(format!("make {target}"))
                    }
                }
            }
            "compose.yml" | "compose.yaml" | "docker-compose.yml" | "docker-compose.yaml" => {
                out.push("docker compose ps".into())
            }
            _ if lock.is_none() => {
                lock = match *name {
                    "pnpm-lock.yaml" | "pnpm-workspace.yaml" => Some("pnpm"),
                    "package-lock.json" | "npm-shrinkwrap.json" => Some("npm"),
                    "yarn.lock" => Some("yarn"),
                    "bun.lock" | "bun.lockb" => Some("bun"),
                    _ => None,
                }
            }
            _ => {}
        }
    }
    let pm = manager.as_deref().or(lock).unwrap_or("npm");
    if let Some(scripts) = scripts
        && matches!(pm, "npm" | "yarn" | "bun" | "pnpm")
    {
        for (name, value) in scripts
            .iter()
            .filter(|(n, v)| valid(n) && v.is_string())
            .take(256)
        {
            if crate::safety::redact(name) != *name
                || crate::safety::is_high_risk(value.as_str().unwrap_or_default())
            {
                continue;
            }
            let run = match (pm, name.as_str()) {
                ("npm", "start" | "test" | "stop" | "restart") => "",
                ("npm" | "bun", _) => "run ",
                (_, "dev" | "build" | "lint" | "test" | "start") => "",
                _ => "run ",
            };
            out.push(format!("{pm} {run}{name}"));
        }
    }
    out
}
pub fn snapshot(db: &Connection, cwd: &Path, cache: bool) -> Result<(Git, Vec<String>)> {
    let mut files = vec![];
    let mut stamp = String::new();
    for dir in cwd.ancestors().take(32) {
        for name in FILES {
            let p = dir.join(name);
            if let Ok(m) = p.symlink_metadata()
                && m.is_file()
                && (!matches!(*name, "package.json" | "Makefile") || m.len() <= 524288)
            {
                stamp.push_str(&format!(
                    "{}:{}:{}:{}:{};",
                    p.display(),
                    m.ino(),
                    m.len(),
                    m.mtime(),
                    m.mtime_nsec()
                ));
                files.push((p, *name));
            }
        }
        if dir.join(".git").exists() {
            break;
        }
    }
    let key = cwd.to_string_lossy();
    let old = db
        .query_row(
            "SELECT project,git,created FROM cache WHERE cwd=?1 AND stamp=?2",
            params![key, stamp],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, i64>(2)?,
                ))
            },
        )
        .optional()?;
    let project = if let Some((p, g, t)) = old {
        if now() - t < GIT_TTL_MS {
            return Ok((serde_json::from_str(&g)?, serde_json::from_str(&p)?));
        }
        serde_json::from_str(&p)?
    } else {
        parse(&files, cwd)
    };
    let git = Git::probe(cwd);
    if cache {
        db.execute(
            "INSERT OR REPLACE INTO cache VALUES(?1,?2,?3,?4,?5)",
            params![
                key,
                stamp,
                serde_json::to_string(&project)?,
                serde_json::to_string(&git)?,
                now()
            ],
        )?;
        db.execute("DELETE FROM cache WHERE rowid IN (SELECT rowid FROM cache ORDER BY created DESC LIMIT -1 OFFSET 64)",[])?;
    }
    Ok((git, project))
}
