# Apiferry launch drafts

Everything here is a draft. You post, publish and send it yourself, from your own accounts.

## Status (2026-12-20, current release 0.2.14)

| Where | Status |
|---|---|
| Hashnode (main article) | Published 2026-12-15 |
| LinkedIn | Posted 2026-12-15 (version A, links in the first comment) |
| Facebook | Posted |
| dev.to | Published 2026-12-17 |
| Medium | Published |
| Rustyard (Rust app store) | Listed: "A Postman-like desktop API client, with a self-hosted server for team sync and chat." |
| AlternativeTo | Submitted 2026-12-14, waiting for review |
| Reddit r/rust | Planned Tue 2027-01-05 |
| Show HN | Planned Wed or Thu 2027-01-06/07, 8 to 10 am US Eastern |
| Reddit r/selfhosted | Planned 2027-01-09/10 |
| Reddit r/webdev | Planned around 2027-01-13 |
| Product Hunt | Scheduled Tue 2027-01-19, 12:01 am PT (2:01 pm Dhaka). Draft complete: tagline, gallery, maker comment, tags. Can still be edited or moved |
| This Week in Rust | Optional: submit in the r/rust week (a small pull request to their repo) |
| Outreach | From 2027-01-05, at most 10 a day |

The published posts keep the 0.2.12 numbers they were written with; they are labelled with that version, so they stay correct. The unposted drafts (Reddit, Show HN, outreach) were updated for 0.2.14 on 2026-12-20.

| File | Where it goes | Role |
|---|---|---|
| `hashnode.md` | Hashnode | **Main article** (canonical home, your real readers are there) |
| `medium.md` | Medium | Technical article, a different angle from the main one |
| `devto.md` | dev.to | Practical "5 minutes" how-to; sets canonical to Hashnode |
| `hacker-news.md` | Hacker News | Show HN title, first comment, etiquette |
| `reddit.md` | Reddit | r/rust, r/selfhosted, r/webdev posts |
| `linkedin.md` | LinkedIn | Two post versions and a first comment |
| `influencer-outreach.md` | Email / DM | Three templates and a checklist |

Every number in these drafts comes from `site/assets/data.js` (measured on Apiferry 0.2.12; the current release is 0.2.14, Postman 11.71.7, Insomnia 13.5.0, Yaak 2026.9.1; one Intel i5-7400 PC on Linux). If the benchmarks change, update the drafts.

## How to use these files

Each file has a **Fields** table (title, tags and so on, to copy field by field) and a line `========== COPY FROM THE NEXT LINE ==========`. Copy only what is below that line. Placeholders you must replace: `https://njmsaikat.hashnode.dev/free-self-hosted-postman-alternative-rust` (after Hashnode is live) and the `{placeholders}` in the outreach templates. Search for `{{` and `TODO` before posting.

## Images (`images/`)

| File | Size | Use it for |
|---|---|---|
| `cover-hashnode-devto-1600x840.png` | 1600×840 | Hashnode and dev.to cover, Medium top image |
| `chart-memory-idle-1200x675.png` | 1200×675 | Inside the Hashnode article under "the measured numbers"; also good for Reddit or X |
| `linkedin-1200x627.png` | 1200×627 | LinkedIn post (version A) |
| `square-1080.png` | 1080×1080 | LinkedIn post (version B), X, Instagram-style cards |

They show only measured numbers (idle memory, with versions). Add one or two real screenshots of the app as well. The images are plain graphics, not app screenshots.

## Are all the latest features in the drafts?

Yes, as of the 0.2.14 release and the site's feature pages: the AI Connect panel for Claude Code, Cursor and other tools (0.2.13), Copy buttons that say Copied (0.2.13), links that open from the desktop app and Star on GitHub (0.2.14), team chat (files, snippets, read ticks, notifications), chat search (Ctrl+F) and pins and the automatic office-network routing (all released in 0.2.12), Vault, find and replace, trash with restore, save-values-from-response, the response viewer, team management and invite links, Git backup, password reset by one-time code, import from a link and Swagger re-sync, mock servers, monitors, published docs, and the MCP server. The Hashnode article has a "More in the app" list. If you add a feature before launch, add one line there.

## About SEO and search volume

I did not use search-volume data. I have no keyword tool here, so I can't give real numbers and I won't make them up. What I did instead: the titles, headings and descriptions use the phrases people type when they look for this (the same ones your site's blog already targets): "Postman alternative", "free Postman alternative for teams", "self-hosted Postman alternative", "lightweight Postman alternative", "Postman without login / offline", "migrate from Postman", "Rust API client". Titles are under 65 characters and descriptions under 160.

To check volume yourself, for free: Google Keyword Planner, Google Search Console (your site's real queries), Google "People also ask" and autocomplete, and Hashnode/dev.to tag pages (the number of followers shows what readers follow). If one phrase clearly wins, change it in the title and the first paragraph.

## Before you post anything (pre-launch checklist)

- [x] Apiferry 0.2.14 (2026-12-17) is out and verified: every release file matches SHA256SUMS, the one-line installers install it, and going back to 0.2.13 or 0.2.12 works. The drafts say 0.2.14 and label the benchmark numbers as 0.2.12. If a newer release appears before you post, update them again.
- [ ] Desktop downloads and the Docker image work from the README one-liners. Test them on a clean machine (Linux, and ideally Windows and macOS). If the first install fails, the launch is wasted.
- [ ] Optional: re-run the benchmarks on 0.2.14 and update `site/assets/data.js` and the drafts. Until then, quote the 0.2.12 numbers with their version, and don't promise a start-up time for 0.2.14 (0.2.13 varied from 0.10 to 0.39 s).
- [x] Real app screenshots are on the site's homepage tour (`site/assets/shots/`: main window, environments, scripts, runner). Still nice to have: a team workspace, chat, and a short GIF.
- [ ] GitHub: one-line description, topics and website URL are set (checked 2026-12-20; `grpc` is the only suggested topic missing). Still to check: social preview image, a pinned "Good first issue" or two.
- [ ] README top section reads well in 10 seconds (it does today; just check it after any edits).
- [x] An AlternativeTo.net listing for Apiferry (submitted 2026-12-14, waiting for review), linked as an alternative to Postman, Insomnia, Bruno, Hoppscotch, Yaak, Chapar, Thunder Client and HTTPie. It shows publicly only once approved; don't link to it before then.
- [ ] Re-check Postman's pricing page before you repeat any pricing claim.
- [ ] Be free for the following 3 days to answer comments and issues.
- [ ] Fill in every `TODO` and `{placeholder}` in the files.

## Publish order

| Day | What | Notes |
|---|---|---|
| 1 (Tue–Thu, morning) | **Hashnode** main article, then the **LinkedIn** post | Copy the Hashnode URL. LinkedIn's first comment links to it. |
| 2 | **dev.to** (set `canonical_url` to Hashnode, then `published: true`) and **Medium** technical article | Each links back to the Hashnode article. |
| 3–4 | **Reddit r/rust** | Read their rules first. |
| 4–5 | **Show HN** | Weekday, 8–10 am US Eastern. Stay online for hours. |
| 6–7 | **Reddit r/selfhosted** | |
| ~Day 10 | **r/webdev** (or the Medium article to r/programming) | |
| From day 2 | **Outreach**, at most 10 a day | One follow-up after a week. |

## Timing advice

- Don't post everywhere in one day. You can't answer everything, and one site's comments feed the next.
- Hacker News and Reddit are the two that need you at the keyboard. Choose days when you are free.
- Avoid weekends and big holidays (and avoid the days right around Christmas and New Year; today is mid-December, so launching in early January may reach more people).
- After the main posts, wait. Reply to everyone for a few days, fix the first real bugs people report, and mention the fix in a comment. That earns more trust than any post.
- Two weeks later, write a short "what I learned from the launch" follow-up. It is a good second chance for people who missed the first.
- Never ask for upvotes or stars in a way that looks like a campaign. Asking once, politely, at the end of an article is fine.

## Honesty rules (keep these)

- Say it is young and mostly one developer.
- Only use measured numbers, with versions and the machine.
- Say Linux is the only measured OS.
- Say Postman does more (Flows, public API network, cloud monitors, integrations).
- Don't invent users, stars, testimonials or quotes.
- Say it is your own project everywhere.
