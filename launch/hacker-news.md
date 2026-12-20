# Show HN draft

Not posted. You post it yourself, from your own account.

## Title (pick one, under 80 characters)

1. `Show HN: Apiferry – Postman-style API client in Rust, 79 MB idle, self-hosted` (77)
2. `Show HN: Apiferry – a native Rust API client with a self-hosted team server` (74)

Option 2 has no numbers in it. HN readers sometimes dislike numbers in titles, so it is the safer one.

Versions (updated 2026-12-20): the current release is 0.2.14. The numbers in the comment are from 0.2.12 and say so. Don't claim a start-up time for 0.2.14: it was not re-measured, and 0.2.13 varied from 0.10 to 0.39 s (median 0.25 s).
Check the length before you submit.

## URL to submit

https://github.com/saikatnjm/apiferry

(Submit the repo, not Medium. Show HN works best when people can try the thing or read the code at once.
If you submit a blog post it looks like marketing.)

## Your first comment

Post this as a reply to your own submission, right after it goes up.

---

Hi HN, I'm Saikat. I built Apiferry because I wanted a Postman-style API client that opens fast, works without an account, and lets a small team share collections through a server they own.

What it is: a native desktop app (Windows, macOS, Linux) drawn with egui. No Electron, no WebView, one process. Alongside it there's a team server: one Rust binary plus one SQLite file, with live sync, roles, history, comments and a built-in chat. The same server code also runs inside the desktop app when you pick "This computer", so working alone needs no setup.

Numbers, measured on one old PC (i5-7400, 8 GB, Ubuntu), 3 runs each, median, whole process tree: Apiferry 0.2.12 idles at 79 MB and was ready in 0.10 s (median). The current release is 0.2.14; I re-measured 0.2.13 at 77 MB idle. Postman 11.71.7 was 599 MB and 9.3 s. Insomnia 13.5.0 was 755 MB. Yaak 2026.9.1 was 438 MB and 2.0 s. The method, raw runs and scripts are in the repo (bench/, scripts/bench-desktop.py). Linux only so far: I haven't measured Windows or macOS.

Compatibility: it imports Postman v2.1 collections and environments (and Insomnia, Hoppscotch, OpenAPI, HAR, cURL), and `pm.*` scripts run on QuickJS. Some things don't carry over (NTLM, Hawk and a few other auth types; monitors and mocks aren't in Postman's export). The full list is in docs/switch-from-postman.md.

Honest limits: it's young and mostly one developer. Postman has much more (Flows, a public API network, cloud monitors, integrations). macOS and Windows builds aren't signed yet.

I'd like to hear what breaks, what you'd miss, and whether my benchmark method is fair. MIT licensed.

---

(Before posting, count the words: should be about 280.)

## Etiquette notes

- Post on a weekday, around 8 to 10 am US Eastern (14:00 to 16:00 in Europe). Avoid weekends and holidays.
- Be ready to stay at the keyboard for the first 2 to 3 hours. Answer every comment, politely, even harsh ones. Never get defensive.
- Do not ask friends to upvote. Do not share a direct link to the thread asking for votes. HN detects vote rings and will bury or flag the post. It is fine to tell people the project exists; let them find the post themselves.
- Do not post it twice. If it gets no attention, wait a good while (weeks) before trying a different angle, and see the HN FAQ on reposts.
- No marketing words: "revolutionary", "blazing", "game-changer". Say what it does.
- Agree with fair criticism ("good point, that's missing, I've opened an issue"). Concede where Postman is better.
- Do not use an AI-written comment style. Edit the draft so it sounds like you.
- Yaak is the closest comparison (also Rust, also a desktop GUI, far more stars). Measured on the same PC: Yaak 438 MB idle and 229 MB installed, Apiferry 79 MB and 18 MB. Yaak uses the OS web engine, which its size does not count. Apiferry's other difference is the self-hosted team server with live sync.
- If someone asks "why not Bruno / Yaak / Hoppscotch": answer honestly. Different trade-offs: Apiferry is closer to Postman's layout and has the self-hosted server and live sync. Bruno keeps collections as plain files in Git, which some teams prefer. Do not trash anyone.
- Make sure the repo's README, the install page and the release downloads work *before* you post. If the one-liner fails for the first visitors, the thread is lost.
- Read the Show HN rules: https://news.ycombinator.com/showhn.html
