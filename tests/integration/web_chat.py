#!/usr/bin/env python3
"""Compile and exercise the web_chat example over HTTP and WebSocket in TCP and UDP relay modes."""
import base64
import hashlib
import os
from pathlib import Path
import socket
import struct
import subprocess
import sys
import tempfile
import time

ROOT = Path(__file__).resolve().parents[2]
VICE = Path(sys.argv[1]).resolve() if len(sys.argv) > 1 else ROOT / "build/vice"

VICE_CLIENT = r'''use net::{ws_connect, ws_write_frame, ws_read_message, tcp_close};
fn main() {
    let av = args();
    var port = 0;
    match (to_i64(av[1])) {
        Option::Some(n) => { port = n; }
        Option::None => { eprint("bad port"); exit_now(2); }
    }
    match (ws_connect("127.0.0.1", port, "/ws")) {
        Result::Ok(stream) => {
            match (ws_write_frame(stream, 1, "from-vice-client", true)) {
                Result::Ok(_) => { }
                Result::Err(e) => { eprint("write: " + e); }
            }
            match (ws_read_message(stream, false)) {
                Result::Ok(msg) => { print(msg.payload); }
                Result::Err(e) => { eprint("read: " + e); }
            }
            match (ws_write_frame(stream, 8, "", true)) {
                Result::Ok(_) => { }
                Result::Err(_) => { }
            }
            tcp_close(stream);
        }
        Result::Err(e) => { eprint("connect: " + e); exit_now(1); }
    }
}
'''


def build_program(source, output):
    env = dict(os.environ, VICE_LIBS=str(ROOT / "libs"))
    subprocess.run([str(VICE), "build", str(source), "-o", str(output)], check=True, env=env)


def free_port():
    s = socket.socket()
    s.bind(("127.0.0.1", 0))
    port = s.getsockname()[1]
    s.close()
    return port


def ws_open(port):
    s = socket.create_connection(("127.0.0.1", port), timeout=5)
    key = base64.b64encode(os.urandom(16)).decode()
    req = (f"GET /ws HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nUpgrade: websocket\r\n"
           f"Connection: Upgrade\r\nSec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\n\r\n")
    s.sendall(req.encode())
    data = b""
    while b"\r\n\r\n" not in data:
        data += s.recv(1024)
    head, rest = data.split(b"\r\n\r\n", 1)
    assert b"101 Switching Protocols" in head, head
    accept = base64.b64encode(hashlib.sha1((key + "258EAFA5-E914-47DA-95CA-C5AB0DC85B11").encode()).digest()).decode()
    assert accept.encode() in head, (accept, head)
    return s, rest


def ws_send(sock, opcode, payload):
    mask = os.urandom(4)
    n = len(payload)
    header = bytes([0x80 | opcode])
    if n < 126:
        header += bytes([0x80 | n])
    elif n < 65536:
        header += bytes([0x80 | 126]) + struct.pack("!H", n)
    else:
        header += bytes([0x80 | 127]) + struct.pack("!Q", n)
    masked = bytes(b ^ mask[i % 4] for i, b in enumerate(payload))
    sock.sendall(header + mask + masked)


def ws_recv(sock, pending):
    def readn(n):
        nonlocal pending
        while len(pending) < n:
            chunk = sock.recv(max(4096, n - len(pending)))
            if not chunk:
                raise EOFError("eof")
            pending += chunk
        out, pending = pending[:n], pending[n:]
        return out

    b = readn(2)
    opcode = b[0] & 0x0F
    masked = bool(b[1] & 0x80)
    length = b[1] & 0x7F
    if length == 126:
        length = struct.unpack("!H", readn(2))[0]
    elif length == 127:
        length = struct.unpack("!Q", readn(8))[0]
    key = readn(4) if masked else b""
    payload = readn(length)
    if masked:
        payload = bytes(x ^ key[i % 4] for i, x in enumerate(payload))
    return opcode, payload, pending


def http_get(port, path="/"):
    s = socket.create_connection(("127.0.0.1", port), timeout=5)
    s.sendall(f"GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n".encode())
    data = b""
    while True:
        chunk = s.recv(65536)
        if not chunk:
            break
        data += chunk
    s.close()
    return data


def wait_port(port, proc):
    deadline = time.time() + 10
    while time.time() < deadline:
        if proc.poll() is not None:
            raise RuntimeError("server exited: " + proc.stderr.read().decode(errors="replace"))
        try:
            s = socket.create_connection(("127.0.0.1", port), timeout=0.2)
            s.close()
            return
        except OSError:
            time.sleep(0.05)
    raise TimeoutError("server did not start")


def run_mode(exe, client_exe, mode):
    port = free_port()
    proc = subprocess.Popen([str(exe), "--port", str(port), mode], stdout=subprocess.PIPE, stderr=subprocess.PIPE)
    try:
        wait_port(port, proc)
        resp = http_get(port, "/")
        assert b"200 OK" in resp and b"Vice Chat" in resp and b"<script>" in resp, resp[:200]
        assert b"Content-Length:" in resp and b"Transfer-Encoding" not in resp
        health = http_get(port, "/health")
        assert b"200 OK" in health and health.endswith(b"ok"), health[-100:]
        missing = http_get(port, "/nope")
        assert b"404 Not Found" in missing
        idle = socket.create_connection(("127.0.0.1", port), timeout=5)
        start = time.time()
        health2 = http_get(port, "/health")
        assert b"200 OK" in health2 and time.time() - start < 2.0, "idle connection stalled server"
        idle.close()

        c1, p1 = ws_open(port)
        c2, p2 = ws_open(port)
        ws_send(c1, 1, b"hello from one")
        op, msg, p1 = ws_recv(c1, p1)
        assert op == 1 and msg == b"hello from one", (op, msg)
        op, msg, p2 = ws_recv(c2, p2)
        assert op == 1 and msg == b"hello from one", (op, msg)
        ws_send(c2, 1, b"reply from two \xc3\xa9\nsecond line")
        op, msg, p1 = ws_recv(c1, p1)
        assert op == 1 and msg == b"reply from two \xc3\xa9\nsecond line", (op, msg)
        op, msg, p2 = ws_recv(c2, p2)
        assert op == 1 and msg == b"reply from two \xc3\xa9\nsecond line", (op, msg)
        big = b"x" * 300
        ws_send(c1, 1, big)
        op, msg, p1 = ws_recv(c1, p1)
        assert op == 1 and msg == big
        op, msg, p2 = ws_recv(c2, p2)
        assert op == 1 and msg == big
        ws_send(c1, 9, b"ping")
        ws_send(c1, 1, b"after-ping")
        op, msg, p1 = ws_recv(c1, p1)
        assert op == 10 and msg == b"ping", (op, msg)
        op, msg, p1 = ws_recv(c1, p1)
        assert op == 1 and msg == b"after-ping", (op, msg)
        op, msg, p2 = ws_recv(c2, p2)
        assert op == 1 and msg == b"after-ping", (op, msg)

        result = subprocess.run([str(client_exe), str(port)], capture_output=True, text=True, timeout=10)
        assert result.returncode == 0 and result.stdout.strip() == "from-vice-client", (result.returncode, result.stdout, result.stderr)
        op, msg, p1 = ws_recv(c1, p1)
        assert op == 1 and msg == b"from-vice-client", (op, msg)
        op, msg, p2 = ws_recv(c2, p2)
        assert op == 1 and msg == b"from-vice-client", (op, msg)

        ws_send(c1, 8, b"")
        op, msg, p1 = ws_recv(c1, p1)
        assert op == 8
        c1.close()
        c2.close()
        print("web_chat OK", mode)
    finally:
        proc.terminate()
        try:
            proc.wait(timeout=3)
        except subprocess.TimeoutExpired:
            proc.kill()


def main():
    with tempfile.TemporaryDirectory() as tmp:
        temp = Path(tmp)
        exe = temp / "web_chat"
        client = temp / "ws_client"
        build_program(ROOT / "examples/web_chat/src/main.vc", exe)
        source = temp / "client.vc"
        source.write_text(VICE_CLIENT)
        build_program(source, client)
        for mode in ("--tcp", "--udp"):
            run_mode(exe, client, mode)
    print("web_chat integration passed")


if __name__ == "__main__":
    main()
