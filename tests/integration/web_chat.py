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
import threading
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


HTTP_APP_CLIENT = r'''use net::{HttpResponse, HttpHeader, http_header_add, http_get, http_post, http_request_url, http_client_request};
fn port_value(s: String) -> i64 {
    match (to_i64(s)) {
        Option::Some(n) => { return n; }
        Option::None => { return -1; }
    }
}
fn report(label: String, r: Result<HttpResponse, String>) {
    match (r) {
        Result::Ok(resp) => { print(label + " " + to_string(resp.status) + " " + resp.body); }
        Result::Err(e) => { print(label + " ERR " + e); }
    }
}
fn main() {
    let av = args();
    let port = port_value(av[1]);
    let base = "http://127.0.0.1:" + to_string(port);
    report("get", http_get(base + "/health"));
    report("post", http_post(base + "/health", "text/plain", "abc"));
    var hdrs: Vec<HttpHeader> = Vec::new();
    hdrs = http_header_add(hdrs, "X-Test", "one");
    report("url", http_request_url("GET", base + "/health", hdrs, ""));
    var empty: Vec<HttpHeader> = Vec::new();
    report("direct", http_client_request("127.0.0.1", port, "GET", "/health", empty, ""));
}
'''

HTTP_CAPTURE_CLIENT = r'''use net::{HttpHeader, http_header_add, http_get, http_post, http_client_request};
fn port_value(s: String) -> i64 {
    match (to_i64(s)) {
        Option::Some(n) => { return n; }
        Option::None => { return -1; }
    }
}
fn main() {
    let av = args();
    let port = port_value(av[1]);
    let base = "http://127.0.0.1:" + to_string(port);
    match (http_get(base + "/hello?x=1")) {
        Result::Ok(_) => { }
        Result::Err(e) => { eprint("get: " + e); exit_now(1); }
    }
    match (http_post(base + "/submit", "application/json", "{\"a\":1}")) {
        Result::Ok(_) => { }
        Result::Err(e) => { eprint("post: " + e); exit_now(1); }
    }
    var hdrs: Vec<HttpHeader> = Vec::new();
    hdrs = http_header_add(hdrs, "X-Test", "yes");
    match (http_client_request("127.0.0.1", port, "PUT", "/custom", hdrs, "body")) {
        Result::Ok(_) => { }
        Result::Err(e) => { eprint("direct: " + e); exit_now(1); }
    }
}
'''

class CaptureServer(threading.Thread):
    def __init__(self, expected):
        super().__init__(daemon=True)
        self.sock = socket.socket()
        self.sock.bind(("127.0.0.1", 0))
        self.sock.listen(5)
        self.sock.settimeout(10)
        self.port = self.sock.getsockname()[1]
        self.requests = []
        self.expected = expected
        self.error = None

    def run(self):
        try:
            for _ in range(self.expected):
                conn, _ = self.sock.accept()
                conn.settimeout(5)
                data = b""
                while b"\r\n\r\n" not in data:
                    chunk = conn.recv(4096)
                    if not chunk:
                        break
                    data += chunk
                head, _, rest = data.partition(b"\r\n\r\n")
                length = 0
                for line in head.split(b"\r\n")[1:]:
                    if line.lower().startswith(b"content-length:"):
                        length = int(line.split(b":", 1)[1].strip())
                while len(rest) < length:
                    chunk = conn.recv(4096)
                    if not chunk:
                        break
                    rest += chunk
                self.requests.append(head + b"\r\n\r\n" + rest)
                conn.sendall(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok")
                conn.close()
        except Exception as error:
            self.error = error
        finally:
            self.sock.close()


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


def run_mode(exe, client_exe, app_client_exe, mode):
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
        result = subprocess.run([str(app_client_exe), str(port)], capture_output=True, text=True, timeout=10)
        assert result.returncode == 0, (result.returncode, result.stdout, result.stderr)
        assert result.stdout.strip().splitlines() == [
            "get 200 ok", "post 404 not found", "url 200 ok", "direct 200 ok"
        ], result.stdout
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
        app_client = temp / "http_app_client"
        capture_client = temp / "http_capture_client"
        build_program(ROOT / "examples/web_chat/src/main.vc", exe)
        for name, text, out in (
            ("client.vc", VICE_CLIENT, client),
            ("app_client.vc", HTTP_APP_CLIENT, app_client),
            ("capture_client.vc", HTTP_CAPTURE_CLIENT, capture_client),
        ):
            source = temp / name
            source.write_text(text)
            build_program(source, out)

        capture = CaptureServer(3)
        capture.start()
        result = subprocess.run([str(capture_client), str(capture.port)], capture_output=True, text=True, timeout=15)
        capture.join(timeout=5)
        assert capture.error is None, capture.error
        assert result.returncode == 0, (result.returncode, result.stdout, result.stderr)
        reqs = capture.requests
        assert len(reqs) == 3, reqs
        r0, r1, r2 = reqs
        host_hdr = f"Host: 127.0.0.1:{capture.port}".encode()
        assert r0.startswith(b"GET /hello?x=1 HTTP/1.1\r\n"), r0
        assert host_hdr in r0 and b"Connection: close" in r0 and b"Content-Length: 0" in r0, r0
        assert r0.endswith(b"\r\n\r\n"), r0
        assert r1.startswith(b"POST /submit HTTP/1.1\r\n"), r1
        assert b"Content-Type: application/json" in r1 and b"Content-Length: 7" in r1, r1
        assert r1.endswith(b"\r\n\r\n{\"a\":1}"), r1
        assert r2.startswith(b"PUT /custom HTTP/1.1\r\n"), r2
        assert b"X-Test: yes" in r2 and b"Content-Length: 4" in r2, r2
        assert host_hdr in r2 and b"Connection: close" in r2, r2
        assert r2.endswith(b"\r\n\r\nbody"), r2
        print("http client helpers OK")

        for mode in ("--tcp", "--udp"):
            run_mode(exe, client, app_client, mode)
    print("web_chat integration passed")

if __name__ == "__main__":
    main()
