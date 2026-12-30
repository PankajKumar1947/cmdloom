use crate::{
    Result, VERSION, commands,
    config::{Paths, is_dir_excluded},
    context::{Git, now},
    history::{self, Event},
    ranking, safety, shell,
};
use lexopt::prelude::*;
use rusqlite::params;
use std::{
    env,
    io::{self, Read},
    path::PathBuf,
};

const HELP: &str = "cmdloom — offline Zsh suggestions
  init zsh
  suggest [--prefix TEXT | --stdin] [--json | --inline] [--cwd PATH]
  capture -- PROGRAM [ARGS...]
  import [FILE]             import recent Zsh history once (defaults to stdin)
  status | clear | pause | resume | enable | disable
  record --command TEXT --exit-code N [--cwd PATH] [--cwd-after PATH]
  feedback accepted|rejected --command TEXT
Use --session ID or CMDLOOM_SESSION for session-specific history.";
fn input(limit: u64) -> Result<String> {
    let mut value = String::new();
    io::stdin().take(limit + 1).read_to_string(&mut value)?;
    if value.len() as u64 > limit {
        return Err("input too long".into());
    }
    Ok(value)
}
pub fn run() -> Result<i32> {
    let mut parser = lexopt::Parser::from_env();
    let action = match parser.next()? {
        Some(Value(v)) => v.string()?,
        None | Some(Long("help") | Short('h')) => {
            println!("{HELP}");
            return Ok(0);
        }
        Some(Long("version") | Short('V')) => {
            println!("cmdloom {VERSION}");
            return Ok(0);
        }
        Some(arg) => return Err(arg.unexpected().into()),
    };
    let paths = Paths::from_env();
    let mut c = paths.load_config()?;
    let mut cwd = env::current_dir()?;
    let mut after = None;
    let mut session = env::var("CMDLOOM_SESSION")
        .unwrap_or_else(|_| format!("shell-{}", unsafe { libc::getppid() }));
    let mut cmd = String::new();
    let (mut json, mut inline) = (false, false);
    let mut code = None;
    let mut duration = 0i64;
    let mut start = None;
    let mut positional = None;
    if action == "capture" {
        let mut args = parser.raw_args()?;
        if args.next().as_deref() != Some(std::ffi::OsStr::new("--")) {
            return Err("capture -- PROGRAM [ARGS...]".into());
        }
        return commands::capture(&paths, &c, &session, &cwd, args.collect());
    }
    while let Some(arg) = parser.next()? {
        match arg {
            Long("cwd" | "cwd-before") => cwd = PathBuf::from(parser.value()?).canonicalize()?,
            Long("cwd-after") => after = Some(PathBuf::from(parser.value()?).canonicalize()?),
            Long("session" | "session-id") => session = parser.value()?.string()?,
            Long("prefix" | "command") => cmd = parser.value()?.string()?,
            Long("stdin") => cmd = input(4096)?,
            Long("exit-code" | "exit") => code = Some(parser.value()?.parse::<i32>()?),
            Long("duration-ms") => duration = parser.value()?.parse()?,
            Long("started-at") => start = Some(parser.value()?.parse()?),
            Long("json") => json = true,
            Long("inline") => inline = true,
            Value(v) if positional.is_none() => positional = Some(v.string()?),
            Long("help") | Short('h') => {
                println!("{HELP}");
                return Ok(0);
            }
            _ => return Err(arg.unexpected().into()),
        }
    }
    if positional.is_some()
        && !matches!(action.as_str(), "init" | "suggest" | "feedback" | "import")
    {
        return Err("unexpected argument".into());
    }
    let excluded = is_dir_excluded(&cwd, &c);
    match action.as_str() {
        "init" if positional.as_deref() == Some("zsh") => shell::init(&c.accept_key),
        "pause" | "resume" | "enable" | "disable" => {
            match action.as_str() {
                "pause" | "resume" => c.collection_paused = action == "pause",
                _ => c.suggestions_enabled = action == "enable",
            }
            paths.save_config(&c)?;
        }
        "status" => {
            let db = history::open(&paths)?;
            let count: i64 = db.query_row("SELECT count(*) FROM events", [], |r| r.get(0))?;
            let status = serde_json::json!({
                "version": VERSION, "events": count, "config": c,
                "config_file": paths.config_file, "database": paths.db_file, "excluded": excluded
            });
            println!("{}", serde_json::to_string_pretty(&status)?);
        }
        "clear" => {
            history::open(&paths)?.execute_batch(
                "PRAGMA secure_delete=ON;
                 BEGIN IMMEDIATE;
                 DELETE FROM events;
                 DELETE FROM feedback;
                 DELETE FROM cache;
                 DELETE FROM flags;
                 COMMIT;
                 PRAGMA wal_checkpoint(TRUNCATE);",
            )?;
        }
        "suggest" => {
            let prefix = positional.unwrap_or(cmd);
            let results = if c.suggestions_enabled
                && !excluded
                && (prefix.is_empty() || safety::allowed(&prefix, &c.excluded_patterns))
            {
                ranking::suggest(&history::open(&paths)?, &c, &cwd, &session, &prefix)?
            } else {
                vec![]
            };
            if json {
                println!("{}", serde_json::to_string(&results)?)
            } else if inline {
                if let Some(s) = results.first() {
                    println!("{}", s.command)
                }
            } else {
                for s in results {
                    println!("{}  —  {} ({:.0}%)", s.command, s.reason, s.score * 100.)
                }
            }
        }
        "record" | "feedback" => {
            let end = after.as_deref().unwrap_or(&cwd);
            if excluded
                || is_dir_excluded(end, &c)
                || c.collection_paused
                || !safety::allowed(&cmd, &c.excluded_patterns)
            {
                return Ok(0);
            }
            let mut db = history::open(&paths)?;
            if action == "record" {
                history::record(
                    &mut db,
                    &c,
                    Event {
                        session: &session,
                        command: &cmd,
                        before: &cwd.to_string_lossy(),
                        after: &end.to_string_lossy(),
                        git: &Git::probe(&cwd),
                        start: start.unwrap_or_else(|| now().saturating_sub(duration)),
                        duration,
                        code: code.ok_or("missing --exit-code")?,
                        output: None,
                    },
                )?;
            } else {
                let accepted = match positional.as_deref() {
                    Some("accepted") => true,
                    Some("rejected") => false,
                    _ => return Err("expected accepted or rejected".into()),
                };
                db.execute(
                    "INSERT INTO feedback(session,command,accepted,created) VALUES(?1,?2,?3,?4)",
                    params![session, cmd, accepted, now()],
                )?;
                history::prune(&db, &c)?;
            }
        }
        "import" => {
            if excluded || c.collection_paused {
                return Ok(0);
            }
            let lines = if let Some(path) = positional {
                use std::io::{Seek, SeekFrom};
                let mut f = std::fs::File::open(path)?;
                let skip = f.metadata()?.len().saturating_sub(4_194_304);
                f.seek(SeekFrom::Start(skip))?;
                let mut bytes = vec![];
                f.take(4194304).read_to_end(&mut bytes)?;
                let s = String::from_utf8_lossy(&bytes);
                if skip > 0 {
                    s.split_once('\n').map_or("", |(_, s)| s).to_owned()
                } else {
                    s.into_owned()
                }
            } else {
                input(4194304)?
            };
            println!(
                "Imported {} entries",
                history::import(&mut history::open(&paths)?, &c, &lines)?
            );
        }
        _ => return Err(HELP.into()),
    }
    Ok(0)
}
