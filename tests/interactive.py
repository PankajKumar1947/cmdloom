"""Exercise real ZLE hooks in an isolated pseudo-terminal."""
import os, pty, select, sqlite3, sys, tempfile, time
from pathlib import Path

binary = Path(sys.argv[1]).resolve()
with tempfile.TemporaryDirectory() as tmp:
    home = Path(tmp)
    pid, fd = pty.fork()
    if not pid:
        os.chdir(tmp)
        os.environ.update(HOME=tmp, CMDLOOM_HOME=str(home/'state'), TERM='xterm',
                          PATH=f'{binary.parent}:/usr/bin:/bin', PS1='READY> ', HISTFILE='')
        os.execvp('zsh', ['zsh', '-f', '-i'])

    def send(data, timeout=.35):
        os.write(fd, data)
        end = time.monotonic() + timeout
        output = b''
        while time.monotonic() < end and select.select([fd], [], [], max(0,end-time.monotonic()))[0]:
            output += os.read(fd, 65536)
        assert b'unknown function' not in output, output
        return output

    try:
        send(b'eval "$(cmdloom init zsh)"\r')
        send(b'cmdloom record --command "touch sentinel" --exit-code 0\r')
        assert b'sentinel' in send(b'tou', .65)
        send(b'\x1b[C')
        assert not (home/'sentinel').exists()
        send(b'\r')
        assert (home/'sentinel').exists()
        send(b'tou', .02)
        assert b'sentinel' not in send(b'x', .4)
        send(b'\x03')
        send(b'cmdloom disable\r')
        assert b'sentinel' not in send(b'tou', .4)
        send(b'\x03')
        send(b'cmdloom enable\r')
        send(b'false\r')
        send(b'cd state\r')
        db = sqlite3.connect(home/'state/history.db')
        events = db.execute('select command,exit_code,cwd_before,cwd_after from events').fetchall()

        assert events[-2][0:2] == ('false',1)
        assert events[-1][2] != events[-1][3]
        assert db.execute('select count(*) from feedback where accepted=1 and event_id is not null').fetchone()[0] == 1
    finally:
        os.write(fd,b'\x03exit\r')
        os.close(fd)
        os.waitpid(pid,0)
