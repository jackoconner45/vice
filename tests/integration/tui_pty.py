#!/usr/bin/env python3
"""Run native TUI integration checks under a pseudo-terminal."""
import fcntl
import os
from pathlib import Path
import pty
import select
import struct
import subprocess
import sys
import tempfile
import termios
import time

ROOT = Path(__file__).resolve().parents[2]
CLEANUP = b"\x1b[0m\x1b[?25h\x1b[?1049l"


def set_winsize(fd, rows, cols):
    fcntl.ioctl(fd, termios.TIOCSWINSZ, struct.pack("HHHH", rows, cols, 0, 0))


def compile_program(vice, root, source, name):
    src = root / f"{name}.vc"
    exe = root / name
    src.write_text(source)
    env = dict(os.environ, VICE_LIBS=str(ROOT / "libs"))
    subprocess.run([str(vice), "build", str(src), "-o", str(exe)], check=True, env=env)
    return exe


def drain(master, out):
    while True:
        ready, _, _ = select.select([master], [], [], 0.05)
        if not ready:
            return
        try:
            data = os.read(master, 4096)
        except OSError:
            return
        if not data:
            return
        out.extend(data)


def run_pty(exe, keys=b"", resize=None, timeout=10):
    master, slave = pty.openpty()
    set_winsize(master, 24, 80)
    original = termios.tcgetattr(slave)
    proc = subprocess.Popen([str(exe)], stdin=slave, stdout=slave, stderr=slave, close_fds=True)
    out = bytearray()
    sent = False
    resized = False
    deadline = time.time() + timeout
    try:
        while time.time() < deadline:
            ready, _, _ = select.select([master], [], [], 0.05)
            if ready:
                try:
                    data = os.read(master, 4096)
                except OSError:
                    data = b""
                if data:
                    out.extend(data)
                else:
                    break
            if not sent and b"K1" in out and proc.poll() is None:
                os.write(master, keys)
                sent = True
            if resize is not None and not resized and b"K2" in out and proc.poll() is None:
                set_winsize(master, resize[0], resize[1])
                os.write(master, b"r")
                resized = True
            if proc.poll() is not None:
                drain(master, out)
                break
        else:
            proc.kill()
            raise AssertionError(f"PTY program timed out; output={bytes(out)!r}")
        code = proc.wait(timeout=2)
        restored = termios.tcgetattr(slave) == original
    finally:
        if proc.poll() is None:
            proc.kill()
            proc.wait()
        os.close(slave)
        os.close(master)
    return code, bytes(out), restored


def main():
    vice = Path(sys.argv[1]).resolve() if len(sys.argv) > 1 else (ROOT / "build" / "vice").resolve()
    if not os.access(vice, os.X_OK):
        sys.exit(f"TUI PTY test: compiler not executable: {vice}")
    (ROOT / "build").mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory(dir=ROOT / "build") as tmp:
        root = Path(tmp)
        interactive = r'''use tui::{enter, leave, flush, cols, rows, move_to, clear_screen, hide_cursor, show_cursor, set_attr, reset_attr, screen_alloc, screen_text, screen_draw, screen_diff, screen_resize, screen_line, read_key, key_name, Key, attr, bold_flag, utf8_encode};
fn main() {
    assert(enter(), "enter");
    assert_eq(cols(), 80, "cols");
    assert_eq(rows(), 24, "rows");
    var s = screen_alloc(24, 80);
    s = screen_text(s, 0, 1, "hello", attr(2, -1, bold_flag()));
    assert(len(screen_diff(s)) > 0, "initial diff");
    s = screen_draw(s);
    assert_eq(screen_diff(s), "", "clean diff");
    write_stdout("K1");
    flush();
    assert_eq(key_name(read_key(2000)), "a", "ascii key");
    assert_eq(key_name(read_key(2000)), "Up", "arrow key");
    assert_eq(key_name(read_key(2000)), utf8_encode(233), "utf8 key");
    write_stdout("K2");
    flush();
    assert_eq(key_name(read_key(2000)), "r", "resize key");
    assert_eq(cols(), 100, "resized cols");
    assert_eq(rows(), 30, "resized rows");
    let grown = screen_resize(s);
    assert_eq(grown.rows, 30, "resize rows");
    assert_eq(grown.cols, 100, "resize cols");
    assert_eq(slice(screen_line(grown, 0), 1, 6), "hello", "resize preserves cells");
    match (read_key(40)) {
        Key::Timeout => { }
        _ => { assert(false, "expected timeout"); }
    }
    move_to(1, 2);
    hide_cursor();
    show_cursor();
    set_attr(0);
    reset_attr();
    clear_screen();
    leave();
    write_stdout("DONE");
    flush();
}
'''
        exe = compile_program(vice, root, interactive, "tui_interactive")
        code, out, restored = run_pty(exe, keys=b"a\x1b[A" + "é".encode(), resize=(30, 100))
        assert code == 0, f"interactive exit {code}: {out!r}"
        assert b"K1" in out and b"K2" in out and b"DONE" in out and b"hello" in out, out
        assert b"\x1b[?1049h" in out and b"\x1b[?25l" in out and b"\x1b[2J" in out, out
        assert CLEANUP in out, out
        assert restored, "terminal attributes were not restored after leave"

        abnormal = r'''use tui::{enter, flush};
fn main() {
    assert(enter(), "enter");
    write_stdout("PARTIAL");
    flush();
    exit_now(7);
}
'''
        exe2 = compile_program(vice, root, abnormal, "tui_abnormal")
        code, out2, restored2 = run_pty(exe2)
        assert code == 7, f"abnormal exit {code}: {out2!r}"
        assert b"PARTIAL" in out2 and CLEANUP in out2, out2
        assert restored2, "terminal attributes were not restored on abnormal exit"

        asserted = r'''use tui::{enter};
fn main() {
    assert(enter(), "enter");
    write_stdout("BEFORE_ASSERT");
    assert(false, "intentional failure");
}
'''
        exe_assert = compile_program(vice, root, asserted, "tui_assert")
        code, out_assert, restored_assert = run_pty(exe_assert)
        assert code != 0, f"assertion exit {code}: {out_assert!r}"
        assert b"BEFORE_ASSERT" in out_assert and CLEANUP in out_assert, out_assert
        assert restored_assert, "terminal attributes were not restored on assertion abort"

        no_tty = r'''use tui::{enter};
fn main() {
    assert(!enter(), "enter should fail without a terminal");
    assert_eq(read_byte(10), -2, "eof read_byte");
    write_stdout("NOTTY");
    flush_stdout();
}
'''
        exe3 = compile_program(vice, root, no_tty, "tui_no_tty")
        env = dict(os.environ, VICE_LIBS=str(ROOT / "libs"))
        result = subprocess.run([str(exe3)], stdin=subprocess.DEVNULL, stdout=subprocess.PIPE,
                                stderr=subprocess.PIPE, env=env, check=True, timeout=5)
        assert result.stdout == b"NOTTY" and result.stderr == b"", result
        assert CLEANUP not in result.stdout, "non-tty enter emitted terminal escapes"
    print("TUI PTY integration tests passed")


if __name__ == "__main__":
    main()
