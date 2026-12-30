use crate::{
    Result,
    config::{Config, Paths},
    context::{Git, now},
    safety,
};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use std::{fs, os::unix::fs::OpenOptionsExt, time::Duration};

pub fn open(paths: &Paths) -> Result<Connection> {
    paths.ensure()?;
    fs::OpenOptions::new()
        .create(true)
        .append(true)
        .custom_flags(libc::O_NOFOLLOW)
        .mode(0o600)
        .open(&paths.db_file)?;
    let db = Connection::open_with_flags(
        paths.data_dir.canonicalize()?.join("history.db"),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE | rusqlite::OpenFlags::SQLITE_OPEN_NOFOLLOW,
    )?;

    db.busy_timeout(Duration::from_millis(250))?;
    if db.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))? == 0 {
        // Changing journal mode can return BUSY immediately during concurrent startup.
        for attempt in 0..5 {
            match db.pragma_update(None, "journal_mode", "WAL") {
                Err(err)
                    if err.sqlite_error_code() == Some(rusqlite::ErrorCode::DatabaseBusy)
                        && attempt < 4 =>
                {
                    std::thread::sleep(Duration::from_millis(5))
                }
                result => {
                    result?;
                    break;
                }
            }
        }
        db.execute_batch("
        BEGIN IMMEDIATE;
        CREATE TABLE IF NOT EXISTS events(
            id INTEGER PRIMARY KEY AUTOINCREMENT, session_id TEXT, command TEXT NOT NULL,
            cwd_before TEXT,cwd_after TEXT,repo_root TEXT,branch TEXT,git_status_summary TEXT,
            started_at INTEGER,duration_ms INTEGER, exit_code INTEGER,previous_event_id INTEGER,
            output_excerpt TEXT, created INTEGER NOT NULL);
        CREATE INDEX IF NOT EXISTS session_idx ON events(session_id,id);
        CREATE INDEX IF NOT EXISTS repo_idx ON events(repo_root,cwd_before,id);
        CREATE INDEX IF NOT EXISTS time_idx ON events(created);
        CREATE TABLE IF NOT EXISTS feedback(id INTEGER PRIMARY KEY,session TEXT,command TEXT,accepted INTEGER,created INTEGER,event_id INTEGER);
        CREATE TABLE IF NOT EXISTS cache(cwd TEXT PRIMARY KEY,stamp TEXT,project TEXT,git TEXT,created INTEGER);
        CREATE TABLE IF NOT EXISTS flags(key TEXT PRIMARY KEY);
        PRAGMA user_version=1;COMMIT;")?;
    }
    Ok(db)
}
pub struct Event<'a> {
    pub session: &'a str,
    pub command: &'a str,
    pub before: &'a str,
    pub after: &'a str,
    pub git: &'a Git,
    pub start: i64,
    pub duration: i64,
    pub code: i32,
    pub output: Option<String>,
}
pub fn record(db: &mut Connection, c: &Config, e: Event) -> Result<()> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    tx.execute("INSERT INTO events(session_id,command,cwd_before,cwd_after,repo_root,branch,git_status_summary,started_at,duration_ms,exit_code,previous_event_id,output_excerpt,created)
    VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,(SELECT max(id) FROM events WHERE session_id=?1),?11,?12)",
    params![e.session,e.command,e.before,e.after,e.git.root,e.git.branch,e.git.summary,e.start,e.duration,e.code,e.output,now()])?;
    tx.execute(
        "UPDATE feedback SET event_id=?1 WHERE command=?3 AND accepted=1 AND id=(
            SELECT max(id) FROM feedback WHERE session=?2 AND event_id IS NULL
            AND id > coalesce((SELECT max(id) FROM feedback WHERE session=?2 AND event_id IS NOT NULL),0)
            AND created >= coalesce((SELECT max(created) FROM events WHERE session_id=?2 AND id<?1),0)
        )", params![tx.last_insert_rowid(),e.session,e.command]
    )?;
    tx.execute(
        "UPDATE cache SET created=min(created,?3) WHERE cwd IN (?1,?2)",
        params![e.before, e.after, now() - crate::project::GIT_TTL_MS],
    )?;
    prune(&tx, c)?;
    tx.commit()?;
    Ok(())
}
pub fn prune(db: &Connection, c: &Config) -> Result<()> {
    let cutoff = now() - i64::from(c.retention_days) * 86400000;
    for table in ["events", "feedback"] {
        db.execute(&format!("DELETE FROM {table} WHERE created<?1 OR id <= (SELECT id FROM {table} ORDER BY id DESC LIMIT 1 OFFSET ?2)"),params![cutoff,c.retention_events])?;
    }
    db.execute("DELETE FROM cache WHERE created<?1", [cutoff])?;
    Ok(())
}
pub fn import(db: &mut Connection, c: &Config, lines: &str) -> Result<usize> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    if tx.execute("INSERT OR IGNORE INTO flags VALUES('imported')", [])? == 0 {
        return Ok(0);
    }
    let mut count = 0;
    let mut continued = false;
    for line in lines.lines() {
        let skip = continued;
        continued = line.ends_with('\\');
        if skip || continued {
            continue;
        }
        let (time, cmd) = line
            .strip_prefix(": ")
            .and_then(|s| s.split_once(';'))
            .and_then(|(header, cmd)| {
                Some((
                    header
                        .split_once(':')?
                        .0
                        .parse::<i64>()
                        .ok()?
                        .checked_mul(1000)?,
                    cmd,
                ))
            })
            .map_or((None, line), |(t, s)| (Some(t), s));
        if safety::allowed(cmd, &c.excluded_patterns) {
            count += tx.execute(
                "INSERT INTO events(command,started_at,created) VALUES(?1,?2,?3)",
                params![cmd, time, time.unwrap_or_else(now)],
            )?;
        }
    }
    prune(&tx, c)?;
    tx.commit()?;
    Ok(count)
}
pub struct Last {
    pub cmd: String,
    pub code: i32,
    pub output: Option<String>,
}
pub fn last(db: &Connection, session: &str, cwd: &str) -> Result<Option<Last>> {
    Ok(db.query_row("SELECT command,exit_code,output_excerpt FROM events WHERE id=(SELECT max(id) FROM events WHERE session_id=?1) AND cwd_before=?2", [session,cwd],|r|Ok(Last{cmd:r.get(0)?,code:r.get(1)?,output:r.get(2)?})).optional()?)
}
