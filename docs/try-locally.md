# Try it locally in one minute

The repository has a small demo API and a ready-made collection for it, so you can try everything without
touching a real API.

## With the desktop app

1. Start the demo API: `python3 scripts/demo-api.py` (it needs Python 3 and nothing else). It runs on
   http://127.0.0.1:4010. Sign in as `demo` / `demo123`.
2. Open Apiferry and pick **This computer**.
3. Press **Ctrl+O** and import `examples/demo-collection.json`, then `examples/demo-environment.json`.
4. Select the **Demo API (local)** environment at the top right.
5. Run **Auth / Sign in**. Its test script saves the token, and every other request uses it.
6. Try **Products** (list, create, update, delete) and **Playground** (echo, 404, 500, and a slow request you
   can cancel).

## With the web app

From a clone of the repository:

```bash
sh scripts/try-locally.sh
```

This starts two things on your own PC. Ctrl+C stops both.

- **Apiferry** on http://127.0.0.1:8793. Open it and create the first account, which becomes the admin. No
  setup code is needed on the same PC.
- **The demo API** on http://127.0.0.1:4010.

Then follow steps 3 to 6 above in the browser.

It uses the server you built (`target/release/apiferry-server`) or the one you installed. Data goes to
`/tmp/apiferry-try`, so a real install is never touched. The demo API keeps everything in memory.
Change the ports with `PORT=9000 API_PORT=5000 sh scripts/try-locally.sh`.
