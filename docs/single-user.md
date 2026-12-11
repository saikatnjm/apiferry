# Using Apiferry alone (no team, no setup)

Everything a single developer needs works without a shared server, free and open source.

**Easiest:** install the desktop app ([one line](../README.md#install)), open it and pick **This computer**.
The server is built into the app: your collections are saved in your own data folder, nothing leaves your PC,
and there is nothing else to run.

**In a browser instead:** run the server on your own PC, bound to your machine only:

```bash
./apiferry-server --host 127.0.0.1 --data ~/.apiferry
```

Open http://localhost:8080, create your account once, and use it like Postman. It uses about 10 MB of RAM
idle. Make it start with your computer using the systemd unit in [self-hosting](self-hosting.md) (Linux),
or Task Scheduler (Windows) or a Login Item (macOS).

Later, if your team wants sync, run the server on a shared machine and import your collections there
(export Postman v2.1 → import).
