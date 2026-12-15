# Teams, workspaces and team updates

Apiferry is organised the way Postman is, so nobody has to learn anything new:

- A **team** is a group of people.
- A **workspace** holds collections and environments. A team can have as many workspaces as it likes.
- Everyone also has **personal** workspaces that only they can open.

No server in the office? One person can host the team from their desktop app: see
[Host a team on this PC](self-hosting.md#host-a-team-on-this-pc). The server's admin can also keep
a Git history of every team workspace: see [Back up to Git](self-hosting.md#back-up-to-git-optional).

Everything on this page is in the **Workspaces** menu at the top left. It opens with a search box:
type part of a name and press Enter to open the first match. The last few workspaces you left are
listed under **Recent**, then **Personal** and one group per team, each sorted by name.

## Workspaces

| Kind | Who can open it |
|---|---|
| Personal | Only you |
| Team | Everyone in the team, with their team role |
| Private (lock icon) | The people you add to it, plus the team's admins and owners |

- **New workspace:** Workspaces → **+ New workspace**, under "Personal" or under a team. Tick
  **Private** to choose who gets in.
- **Share a personal workspace:** open it, click **Share** (or Workspaces → **Workspace settings…**)
  and move it into a team. Its collections and environments come along. You can move it back later.
- **Private workspace:** in Workspace settings, add teammates and give each one a role there.
  A role given in the workspace can be higher than the person's team role.
- You always keep at least one personal workspace. If you move your last one into a team,
  a fresh "My Workspace" appears.

## Teams

- **Create a team:** Workspaces → **+ Create team**. You become its owner and it gets a first workspace.
  Anyone can create a team (an admin can switch that off with `APIFERRY_USERS_CREATE_TEAMS=0`).
- **Add people by email:** Workspaces → the team's **Members & invites** (or **Invite** at the top).
  Type an email and pick a role.
  - The email already has an account: the person is added and sees the team at once.
  - It has no account yet and you are the **server's admin**: Apiferry creates one and shows you
    a **temporary password once**. Pass it on. At first sign-in the person must choose their own
    password.
  - It has no account yet and you are not the server's admin: send an invite link instead, or
    ask the admin to create the account. (Only the server's admin makes accounts for other
    people, so nobody can hold the password to someone else's address.)
- **Invite link:** in the same dialog, pick a role and click **Create invite link**. It works for
  7 days and up to 25 people. Whoever opens it signs in, or creates an account right there with
  a password of their own, and joins the team. Revoke it at any time.
  - A link only adds people. It never changes the role of someone who is already in the team.
- **Copy message for them:** next to a new temporary password or invite link. It copies a short
  message to paste in chat: where to download Apiferry (skip if installed), the server address,
  and how to sign in or join. Apiferry sends no email.
  - Someone who left the team or was removed can't come back with a link. An admin adds them again.
  - A link stops working when the person who made it leaves the team or is no longer an admin.
- **Leave or remove:** in the members list. A person who leaves a team loses its workspaces,
  including private ones they created (the team keeps them).

### Roles

| Role | Can |
|---|---|
| Viewer | Open and send requests |
| Editor | Change requests, collections and environments; create workspaces in the team |
| Admin | Add and remove people, change roles, open every workspace of the team, rename the team |
| Owner | Everything, including deleting the team. A team always has at least one owner |

Nobody can give a role higher than their own. A team belongs to its owners: the server's admin
manages accounts, and cannot open or delete a team they are not part of.

## Your account

User menu (your initial, top right) → **Account (name, password)**: change your name or your
password. Changing the password signs your other devices out.

The server's admins manage accounts in **Server admin** (desktop app: user menu → **Server admin**;
browser app: user menu → **Users (admin)**): add people, make someone an admin, turn off their
two-step sign-in, delete an account, and reset passwords. In the desktop app, **AI tools** there
lists the AI tools each person has connected with their API tokens, and lets an admin revoke a
token ([more](mcp.md#3-see-which-ai-tools-are-connected)).

At their first sign-in they choose their own password, and can fix the name you typed (or that was
made from their email). Anyone can change their name later in **Account**.

**Add a person** makes their account, but doesn't put them in a team. They show as **Pending** in
**People**, and nobody sees them in chat or Members yet. Once they sign in and choose their own
password, they ask to join (below), and you approve them.

### Waiting for a team

Someone who has an account but no team sees no team workspaces. When they sign in, the server asks
the admins once to add them: it shows in **Server admin → Requests → Team access** (and in the
count on the user menu). **Add to *team*** makes them an editor of that team, and the team's
workspaces appear for them at once; **Turn down** says no, and they aren't asked about again. Until
then they see a note that an admin has been asked.

While an account still has a password someone else chose, it can't create API tokens.

### Forgot your password?

No email server is needed. A reset is a short one-time code that an admin tells you:

1. On the sign-in screen, click **Forgot password?** (beside Password). Type your email and click
   **Request reset code**.
2. The admins see it in **Server admin → Requests** (with a count on the user menu) as
   "*Name* forgot their password". One of them checks with you that you asked, then clicks
   **Approve & get code**. They get a code like `K7M-P2X` and give it to you in person or by phone.
3. Back on the sign-in screen, step 2 (or **I already have a code**): type your email, the code and
   your new password twice, then **Reset password and sign in**.

An admin can also make a code without a request: **Server admin → People → Reset password**.

The code works once, for 15 minutes, and stops working after 5 wrong tries. The server keeps only a
hash of it. Setting the new password signs the person out everywhere and removes their API tokens.
**Ask my admins** answers the same whether or not the email has an account, and is limited to 10
requests an hour from one address. Every step is in the audit log.

**You are the only admin (or the only person):** on the computer that runs the server, run:

```sh
apiferry-server --reset-password you@example.com
```

Use your own email. It prints a temporary password; sign in with it and choose your own. Add
`--data DIR` if the server keeps its data somewhere other than the default. It is safe while the
server is running.

- Installed as a service by the one-line installer: `~/.local/bin/apiferry-server --reset-password you@example.com`
- Installed as root (system service): `sudo /usr/local/bin/apiferry-server --reset-password you@example.com --data /var/lib/apiferry`
- Docker Compose: `docker compose exec apiferry apiferry-server --reset-password you@example.com`

Tip: make a second admin, so someone can approve your own reset.

## Team updates

When someone changes an API, the team needs to hear about it. Instead of writing in a separate
chat channel, post it where the request is.

Team updates are **off** until the server's admin switches them on: **Settings → Team updates
on this server**. Then:

- The **bell** at the top opens the updates of the open workspace. Write a note and press Enter.
- **Notify team** next to Save posts an update about the request you have open. Teammates
  click it to open that request.
- If something looks out of date, press the **Refresh** button next to the bell (or F5): it reloads the workspace without closing your tabs.
- Unread counts show on the bell and next to each workspace in the Workspaces menu.
- Each person chooses how to be told, in Settings: a **system notification** when Apiferry is
  in the background, and a short **sound**. The window title also shows the unread count.
- Updates stay inside their workspace: a private workspace's updates reach only its people.
- You can delete your own posts; admins and owners can delete any post in their workspace.
- AI assistants can post too, with the `notify_team` tool. See [AI / MCP](mcp.md).

It is a feed for "I changed this". To talk it over, use Team chat (below). The newest
500 posts per workspace are kept.

## Team chat (desktop app)

**Chat** in the left icon bar opens your team's chat. It's the same in every workspace of the team,
so switching workspaces never hides a conversation. The number on it is how many messages you
haven't read yet, and Chat opens where they are.

The left side lists every conversation, newest first: channels and people together, each with
the last message, its time and how many you haven't read. **Search chats** filters it by name.

- **Channels** belong to the team: it starts with `#general`. Editors can make more with **+**;
  right-click a channel to rename or archive it (whoever made it, or a team owner or admin).
  Deleting a workspace leaves the team's chat as it is.
- **Direct messages**: click a person in the list. There's one conversation per pair of
  people, wherever either of you opens it. Only the two of you see it.
- Your messages are on the right, others' on the left, with the time in each one. In a direct
  message, ✓ means sent and ✓✓ (coloured) means the other person has read it. A bar marks
  where the messages you hadn't read start.
- A new message from someone else plays a short sound, also while Apiferry is minimized, but
  not for the chat you are reading. The unread count shows in the window title, such as
  "(3) Apiferry", as a red badge on the taskbar button on Windows, and on the dock icon on
  Ubuntu and other GNOME or KDE desktops. In the background, the taskbar button also flashes.
  **Settings → Notifications** picks the sound (Chime, Ding, Pop, Triple or Knock) and its
  volume, turns each of these off, or limits the sound to direct messages and @mentions.
- The team's people show at the top right (hover for the list, click for the team); team
  admins also get an **Invite** button there.
- **Enter** sends, **Shift+Enter** starts a new line. Type `@` and a name to mention someone:
  they see the message highlighted, and a banner under the bell. The smiley button adds emoji.
- **Attach** (the paperclip) adds:
  - a **text snippet** (below);
  - a **file** from your computer, up to 10 MB. Teammates click it to download it into their
    Downloads folder (never over another file); pictures and documents then open, anything
    else, such as a program or script, is only saved;
  - a request, collection or environment as a card. Teammates click the card to open it.
- On a request tab, **Save ▾ → Share in chat** opens chat with that request attached and
  "I changed this request." ready to send.
- Edit or delete your own messages (hover a message). Admins can delete any message in a
  channel. Deleting a message deletes its file or snippet too.
- Viewers can chat too. A card can point to a request in any workspace both sides can open.
- **Search** (the magnifier at the top right, or **Ctrl+F** in a chat) finds messages by their
  text, or by the name on a shared card. **This chat** searches the open conversation; **All
  chats** searches every channel and direct message you can read. Type at least 2 characters;
  the newest 50 matches show. Click one to jump to the message, with the messages around it.
- **Pin** a message to keep it at hand (hover it → **Pin**). Anyone who can read the chat can
  pin or unpin, up to 50 per chat. **📌** at the top shows how many are pinned and opens the
  list; click one to jump to it. Deleting a message removes its pin too.

### Text snippets

A snippet is a piece of text to share as it is: a response body, a log, a query, code.
**Attach → Text snippet** opens **Create snippet** with what you had typed: give it a title
(optional), pick its type or leave **Auto detect** (JSON, XML, HTML, GraphQL, shell, SQL,
JavaScript, Python, YAML… are recognised), and add a message if you like. In the chat it shows
its first 8 lines coloured, with **Copy**; **Show all** opens it whole. Snippets can be up to
256 KB, and only the people who can read the conversation can open one.

Snippets have their own API (`POST /api/snippets`, `GET /api/snippets/{id}`); chat only links
to them, so they can get a place of their own in the app later.

Chat loads only when you open it and keeps at most 200 messages of the open channel in memory;
scroll up to load older ones. Nothing polls: messages arrive over the same live connection
as everything else. Files, pictures and snippets download only when you click them. Chat needs
a team server; "This computer" has nobody to talk to. Search and pins need the team server from
the same release as the app; with an older server their buttons are hidden until it's updated.

## Only on this device

Some values should stay on your computer: your own token, a password, a request body with
real customer data. On a request, click the **lock**:

- on a row in **Params** or **Headers**: that one value;
- above **Authorization** or **Body**: the whole auth or body.

A locked value is never sent to the server. Teammates get the request with that value empty
and a note that it is kept private; they can type their own, which stays on *their* computer.
Everything else, including saved examples and mock servers, is shared as usual. Click the lock
again to share the value with the team.

Locked values live in `device-values.json` in the app's settings folder. They are not in
exports, published docs or monitors (those run on the server), and a duplicated request
starts without them.

## Autosave

**Settings → Autosave**. Off by default, so saving works like Postman (Ctrl+S).

When it is on, changes to requests, collections and environments save by themselves after the
**Autosave delay** (0.5 to 600 seconds after your last change; 2 seconds unless you change it).

- A short delay keeps teammates current. A long one means fewer saves while you type.
- If a teammate saved a newer version while you were editing, autosave stops for that item and
  tells you. Your edits are kept, and only a manual Save overwrites theirs.
- Offline, it waits and saves when the connection is back.
- A new request that has no place yet is not autosaved: save it once into a collection first.

## How sync works

Every collection, folder, request and environment has a revision number. Saving sends the revision you
started from. The server stores the change, bumps the revision and pushes it over a WebSocket to everyone who
can open that workspace, and to nobody else. If someone saved first, you get a **Use theirs / Keep mine**
choice instead of overwriting their work (autosave stops and asks, too). After a reconnect, the app reloads
the workspace so nothing is missed.
