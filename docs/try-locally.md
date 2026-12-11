# Try it locally in one minute

```bash
sh scripts/try-locally.sh
```

This starts two things on your own PC, and Ctrl+C stops both:

- **Apiferry** on http://127.0.0.1:8793. Open it and create the first account, which becomes the admin. No code is needed when you open it on the same PC.
- **A demo API** on http://127.0.0.1:4010: a small shop with sign-in, products and test helpers. Sign in as `demo` / `demo123`.

Data goes to `/tmp/apiferry-try`, so a real install is never touched. The demo API keeps everything in memory.

## Try the demo collection

1. In Apiferry, click **Import** and pick `examples/demo-collection.json`. Then import `examples/demo-environment.json`.
2. Select the **Demo API (local)** environment at the top right.
3. Run **Auth / Sign in**. Its test script saves the token, and every other request uses it.
4. Try **Products** (list, create, update, delete) and **Playground** (echo, 404, 500, and a slow request you can cancel).

To run the demo API on its own, use `python3 scripts/demo-api.py [port]`. It needs Python 3 and nothing else.
