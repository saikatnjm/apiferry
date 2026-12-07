# Using Apiferry alone (no team, no setup)

Everything a single developer needs works without a shared server, free and open source.

**Today:** run the server on your own PC, bound to your machine only:

```bash
./apiferry-server --host 127.0.0.1 --data ~/.apiferry
```

Open http://localhost:8080, create your account once, and use it like Postman. Nothing leaves
your PC. It uses about 10 MB of RAM idle, so leaving it running costs nothing. Make it start
with your computer using the systemd unit in [self-hosting](self-hosting.md) (Linux), or
Task Scheduler (Windows) or a Login Item (macOS).

Later, if your team wants sync, run the same server on a shared machine and import your
collections there (export Postman v2.1 → import).

**Coming:** the desktop app will ship with the server built in, so single users just install
and open it.
