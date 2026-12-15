# LinkedIn post drafts

Posted 2026-12-15 (Version A, with the image and the links comment).

LinkedIn tips: the first two lines show before "see more", so they carry the post. Put links in the first comment, not the post body (LinkedIn tends to show posts with outside links to fewer people). Post on a weekday morning. Add one image: a screenshot of the app, or the memory table as a picture. 3 to 5 hashtags at the end.

---

## Version A: the story (recommended)

**Image:** `images/linkedin-1200x627.png`

========== COPY FROM THE NEXT LINE ==========

I got tired of waiting for Postman to open, so I built my own API client.

It's called Apiferry. It's free, open source, and written in Rust.

Why I did it:
• Postman takes several seconds to open and sits on hundreds of MB, even when I'm not using it
• It wants a login, and my team's collections live in someone else's cloud
• I wanted to share requests with colleagues through a server we own

What I measured, on one old PC (i5-7400, 8 GB, Ubuntu), median of 3 runs:
• Apiferry 0.2.12: 79 MB idle, ready in about a tenth to a quarter of a second
• Postman 11.71.7: 599 MB idle, ready in 9.3 s
• Insomnia 13.5.0: 755 MB idle

It's a native app with no browser inside. For teams there's an optional self-hosted server: one small program and one SQLite file, with live sync, roles, history and chat. You can import your Postman collections and your scripts run as they are.

Being honest: it's young, I'm the only main developer, and Postman still does a lot more. Windows and macOS aren't benchmarked yet.

If you use an API client every day, I'd really like to know what would stop you switching.

Links in the first comment.

#Rust #OpenSource #API #DeveloperTools #Postman

**First comment (post right after):**
Website and benchmarks (method and scripts included): https://saikatnjm.github.io/apiferry/benchmarks.html
Code: https://github.com/saikatnjm/apiferry
Full write-up: https://njmsaikat.hashnode.dev/free-self-hosted-postman-alternative-rust

---

## Version B: short

**Image:** `images/square-1080.png`

========== COPY FROM THE NEXT LINE ==========

I built an open-source Postman alternative in Rust.

79 MB idle instead of 599 MB. Opens in under a quarter of a second. Optional self-hosted team server, no account and no seat limits.

It's my own project, it's young, and I'd love feedback from anyone who sends API requests all day.

Numbers and method are public (first comment).

#Rust #OpenSource #API #DeveloperTools

First comment: https://github.com/saikatnjm/apiferry · https://saikatnjm.github.io/apiferry/benchmarks.html

---

## Notes

- Use the real names ("Postman 11.71.7") only with the version, as above. Don't add claims like "10x faster" that aren't in the table.
- LinkedIn is full of hiring and company people. If you add a line about being open to work, collaborations or sponsors, only say it if it's true.
- Reply to every comment in the first day. Thank people who give criticism.
- Post it the same day as Hashnode or one day after, so the link in the comment works. It doesn't need to wait for Show HN.
