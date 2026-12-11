# Using Apiferry alone

Everything one developer needs works without a team server, free.

## The desktop app (easiest)

1. Install the desktop app with [one line](install.md#desktop-app).
2. Open it and pick **This computer**.

That's it. The server is built into the app: your collections are saved in a folder on your computer,
nothing leaves your PC, and there is nothing else to run. Requests go straight from your PC, so `localhost`
and office-network APIs work.

Your files live here:

| System | Collections and environments | Settings, history, open tabs |
|---|---|---|
| Linux | `~/.local/share/apiferry-native/local` | `~/.config/apiferry-native` |
| macOS | `~/Library/Application Support/apiferry-native/local` | `~/Library/Application Support/apiferry-native` |
| Windows | `%LOCALAPPDATA%\apiferry-native\local` | `%APPDATA%\apiferry-native` |

To keep a copy of everything, use **Settings → Data → Export all data**. It writes one file that any
Apiferry (or Postman) can import.

## In a browser instead

Run the server on your own PC, reachable only from your PC:

```bash
apiferry-server --host 127.0.0.1
```

Open http://localhost:8080 and create your account once. No setup code is needed on your own PC.

## Later, with a team

When your team wants to share, [set up a team server](install.md#team-server). In the desktop app, open the
workspace menu in the top bar and choose **Add a team server**. To move your collections over, use
**Settings → Data → Export all data** on **This computer**, then **Import** on the team server.
