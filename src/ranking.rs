use crate::{
    Result,
    config::Config,
    context::{available, now},
    history, project, safety,
};
use rusqlite::{Connection, params};
use serde::Serialize;
use std::{collections::BTreeMap, path::Path};

#[derive(Serialize)]
pub struct Suggestion {
    pub command: String,
    pub reason: &'static str,
    pub score: f64,
}

fn diagnostic(output: &str) -> Option<String> {
    let msg = output.to_ascii_lowercase();
    if msg.contains("eaddrinuse")
        || msg.contains("address already in use")
        || msg.contains("port ") && msg.contains("in use")
    {
        for part in msg.rsplit([':', ' ']) {
            let digits = part
                .chars()
                .take_while(char::is_ascii_digit)
                .collect::<String>();
            if let Ok(port) = digits.parse::<u16>()
                && port > 0
            {
                return Some(format!("lsof -nP -iTCP:{port} -sTCP:LISTEN"));
            }
        }
    }
    if msg.contains("cannot connect to the docker daemon") {
        return Some("docker info".into());
    }
    if msg.contains("merge conflict") || msg.contains("unmerged files") {
        return Some("git status".into());
    }
    if msg.contains("cannot find module") || msg.contains("err_module_not_found") {
        return Some("npm ls --depth=0".into());
    }
    None
}
fn eligible(cmd: &str, cwd: &Path, project: &[String], git: bool, c: &Config) -> bool {
    if !cmd
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b" -_./:=+@,".contains(&b))
        || !safety::allowed(cmd, &c.excluded_patterns)
        || safety::is_high_risk(cmd)
    {
        return false;
    }
    let mut words = cmd.split_whitespace();
    let Some(tool) = words.next() else {
        return false;
    };
    if tool.contains('/') || !available(tool) {
        return false;
    }
    let args: Vec<_> = words.collect();
    if args.iter().any(|a| {
        a.split([':', '.', '-']).any(|part| {
            matches!(
                part.to_ascii_lowercase().as_str(),
                "deploy"
                    | "destroy"
                    | "publish"
                    | "purge"
                    | "delete"
                    | "wipe"
                    | "reset"
                    | "drop"
                    | "force"
            )
        }) || matches!(
            *a,
            "push"
                | "publish"
                | "deploy"
                | "destroy"
                | "delete"
                | "drop"
                | "prune"
                | "uninstall"
                | "remove"
                | "reset"
                | "clean"
                | "kill"
                | "rm"
                | "down"
                | "truncate"
                | "purge"
        ) || (a.contains('/') || a.starts_with('.')) && !cwd.join(a).exists()
    }) {
        return false;
    }
    match tool {
        "npm" | "pnpm" | "yarn" | "bun" | "make" => {
            project.iter().any(|s| s == cmd) || cmd == "npm ls --depth=0"
        }
        "docker" if args.first() == Some(&"compose") => project.iter().any(|s| s == cmd),
        "git" => {
            git && matches!(
                args.first(),
                Some(
                    &("status"
                        | "log"
                        | "diff"
                        | "show"
                        | "add"
                        | "branch"
                        | "ls-files"
                        | "describe"
                        | "rev-parse")
                )
            )
        }
        "kubectl" | "helm" | "terraform" | "aws" | "gcloud" | "az" | "rsync" | "sftp" | "sh"
        | "bash" | "zsh" | "xargs" | "kill" | "pkill" | "rm" | "rmdir" | "mv" | "chmod"
        | "chown" | "ssh" | "scp" | "curl" | "wget" | "su" | "dd" | "eval" | "exec" | "find"
        | "env" | "command" | "nohup" => false,
        _ => true,
    }
}
pub fn suggest(
    db: &Connection,
    c: &Config,
    cwd: &Path,
    session: &str,
    prefix: &str,
) -> Result<Vec<Suggestion>> {
    let (git, project) = project::snapshot(db, cwd, !c.collection_paused)?;
    let dir = cwd.to_string_lossy();
    let last = history::last(db, session, &dir)?;
    let prev = last.as_ref().map(|e| e.cmd.as_str());
    let failed = last.as_ref().is_some_and(|e| e.code != 0);
    let mut pool = BTreeMap::<String, (f64, &'static str)>::new();
    for cmd in &project {
        let score = match cmd.split_whitespace().last() {
            Some("dev" | "start:dev") => 0.86,
            Some("test") => 0.80,
            Some("start" | "ps") => 0.76,
            Some("build") => 0.72,
            _ => 0.65,
        };
        pool.insert(cmd.clone(), (score, "Discovered in this project"));
    }
    if git.root.is_some() {
        pool.insert("git status".into(), (0.54, "Inspect repository state"));
        if git.summary.as_deref().unwrap_or("").contains("modified") {
            pool.insert("git diff".into(), (0.79, "Review unstaged changes"));
        }
        if git.summary.as_deref().unwrap_or("").contains("staged")
            || !failed && prev.is_some_and(|p| p.starts_with("git add "))
        {
            pool.insert("git diff --cached".into(), (0.96, "Review staged changes"));
        }
    }
    let mut query = db.prepare(
        "SELECT e.command, max(e.created), count(*), avg(coalesce(e.exit_code=0,0.5)),
         max(e.cwd_before=?1), max(coalesce(p.command=?3 AND p.exit_code=0 AND e.exit_code=0,0))
        FROM events e LEFT JOIN events p ON p.id=e.previous_event_id
        WHERE (e.cwd_before=?1 OR e.repo_root=?2 OR (e.cwd_before IS NULL AND ?4!='')) AND instr(e.command,?4)=1
        GROUP BY e.command ORDER BY 6 DESC,2 DESC LIMIT 100")?;
    let mut rows = query.query(params![dir, git.root, prev, prefix])?;
    while let Some(row) = rows.next()? {
        let cmd: String = row.get(0)?;
        let age = now().saturating_sub(row.get::<_, i64>(1)?).max(0) as f64;
        let freq = row.get::<_, f64>(2)?;
        let success = row.get::<_, f64>(3)?;
        if success == 0.0 {
            continue;
        }
        let local = row.get::<_, Option<bool>>(4)?;
        let transition = row.get::<_, bool>(5)?;
        let relevance = pool.get(&cmd).map_or(0., |v| v.0);
        let score = match local {
            Some(true) => 0.30,
            Some(false) => 0.22,
            None => 0.0,
        } + if transition { 0.25 } else { 0.0 }
            + 0.20 * relevance
            + 0.10 / (1. + age / 86400000.)
            + 0.10 * freq.min(5.) / 5.
            + 0.05 * success;
        if score > relevance {
            pool.insert(
                cmd,
                (
                    score,
                    if transition {
                        "Successful next step in this project"
                    } else {
                        "Recent history"
                    },
                ),
            );
        }
    }
    if let Some(e) = last.filter(|e| e.code != 0) {
        pool.remove(&e.cmd);
        if let Some(cmd) = e.output.as_deref().and_then(diagnostic) {
            pool.insert(cmd, (1.0, "Diagnostic based on captured error"));
        } else {
            for (_, reason) in pool.values_mut() {
                *reason = if e.output.is_none() {
                    "Previous command failed, output unavailable"
                } else {
                    "Previous command failed, cause unknown"
                }
            }
        }
    }
    let mut result = pool
        .into_iter()
        .filter(|(cmd, _)| {
            cmd.starts_with(prefix) && eligible(cmd, cwd, &project, git.root.is_some(), c)
        })
        .map(|(command, (score, reason))| Suggestion {
            command,
            score,
            reason,
        })
        .collect::<Vec<_>>();
    result.sort_by(|a, b| b.score.total_cmp(&a.score));
    result.truncate(3);
    Ok(result)
}
