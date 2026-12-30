use crate::{
    Result,
    config::{Config, Paths, is_dir_excluded},
    context::{Git, now},
    history::{self, Event},
    safety,
};
use std::{
    ffi::OsString,
    io::{Read, Write},
    os::unix::process::ExitStatusExt,
    path::Path,
    process::{Command, Stdio},
    sync::{
        Mutex,
        atomic::{AtomicI32, Ordering},
    },
    thread,
};
static CHILD: AtomicI32 = AtomicI32::new(0);
extern "C" fn relay(sig: i32) {
    let pid = CHILD.load(Ordering::Relaxed);
    if pid > 0 {
        unsafe {
            libc::kill(pid, sig);
        }
    }
}
fn forward(mut input: impl Read, mut output: impl Write, tail: &Mutex<Vec<u8>>) {
    let mut buf = [0; 4096];
    loop {
        match input.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                let _ = output.write_all(&buf[..n]);
                let _ = output.flush();
                let mut data = tail.lock().unwrap();
                data.extend_from_slice(&buf[..n]);
                let excess = data.len().saturating_sub(8192);
                data.drain(..excess);
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => break,
        }
    }
}
pub fn capture(
    paths: &Paths,
    c: &Config,
    session: &str,
    cwd: &Path,
    args: Vec<OsString>,
) -> Result<i32> {
    let program = args.first().ok_or("capture -- PROGRAM [ARGS...]")?;
    let cmd = args
        .iter()
        .map(|a| a.to_string_lossy())
        .collect::<Vec<_>>()
        .join(" ");
    let save = !c.collection_paused
        && !is_dir_excluded(cwd, c)
        && safety::allowed(&cmd, &c.excluded_patterns)
        && std::env::var_os("CMDLOOM_SKIP").is_none();
    let git = if save {
        Git::probe(cwd)
    } else {
        Git::default()
    };
    let start = now();
    let mut process = Command::new(program);
    process.args(&args[1..]);
    if save {
        process.stdout(Stdio::piped()).stderr(Stdio::piped());
    }
    let mut child = match process.spawn() {
        Ok(child) => child,
        Err(e) => {
            eprintln!("cmdloom capture: {e}");
            return Ok(if e.kind() == std::io::ErrorKind::NotFound {
                127
            } else {
                126
            });
        }
    };
    CHILD.store(child.id() as i32, Ordering::Relaxed);
    // This short-lived CLI runs one child. The handler only forwards signals.
    for sig in [libc::SIGINT, libc::SIGTERM, libc::SIGHUP, libc::SIGQUIT] {
        unsafe {
            libc::signal(sig, relay as *const () as libc::sighandler_t);
        }
    }
    let tail = Mutex::new(Vec::new());
    let status = thread::scope(|scope| {
        if let (Some(out), Some(err)) = (child.stdout.take(), child.stderr.take()) {
            scope.spawn(|| forward(out, std::io::stdout(), &tail));
            scope.spawn(|| forward(err, std::io::stderr(), &tail));
        }
        let status = child.wait();
        CHILD.store(0, Ordering::Relaxed);
        status
    })?;
    let code = status
        .code()
        .unwrap_or_else(|| 128 + status.signal().unwrap_or(0));
    if save {
        let data = tail.into_inner().unwrap();
        let text = String::from_utf8_lossy(&data);
        let text = if data.len() == 8192 {
            text.split_once('\n').map_or("", |(_, s)| s)
        } else {
            &text
        };
        let dir = cwd.to_string_lossy();
        let event = Event {
            session,
            command: &cmd,
            before: &dir,
            after: &dir,
            git: &git,
            start,
            duration: now() - start,
            code,
            output: Some(safety::sanitize_output_excerpt(text)),
        };
        if let Err(e) = history::open(paths).and_then(|mut db| history::record(&mut db, c, event)) {
            eprintln!("cmdloom: could not store capture: {e}")
        }
    }
    Ok(code)
}
