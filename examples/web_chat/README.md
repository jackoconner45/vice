# web_chat

A small two-window WebSocket chat app built only on the foundational `net`
library (`libs/net.vc`). It serves an HTML/JS UI at `/`, a health check at
`/health`, and a WebSocket endpoint at `/ws`.

The default port is `5050` on `0.0.0.0`; `--port N` and `--host ADDR`
override them. `--tcp` (default) and `--udp` (or `--transport tcp|udp`) switch
the server's internal chat relay transport between a loopback TCP connection
and a loopback UDP datagram socket. Browser WebSocket connections always use
TCP; the flag selects how chat messages are relayed inside the app. If another
process owns IPv4 port 5050, use `--host ::1` to bind IPv6 loopback instead.

```sh
VICE_LIBS="$PWD/libs" build/vice run examples/web_chat/src/main.vc --tcp
# or: --udp, --port 5051, --transport udp, --host ::1
```

Open `http://localhost:5050` in two browser windows and send messages back and
forth. The automated integration check is
`python3 tests/integration/web_chat.py build/vice` (runs both relay modes on
ephemeral ports so it never clashes with an existing server).
