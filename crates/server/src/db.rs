//! SQLite storage. One connection behind a mutex (WAL mode): queries are tiny and fast,
//! which keeps the server small and simple to run.
use apiferry_core::import::{ImportedCollection, ImportedItem};
use apiferry_core::*;
use rusqlite::{params, Connection, OptionalExtension, Row};
use serde_json::json;

pub type Db = std::sync::Mutex<Connection>;

pub fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

pub fn new_id() -> String {
    let mut b = [0u8; 12];
    getrandom::getrandom(&mut b).expect("OS random source");
    b.iter().map(|x| format!("{x:02x}")).collect()
}

const SCHEMA: &str = "
    CREATE TABLE IF NOT EXISTS users(
       id TEXT PRIMARY KEY, name TEXT NOT NULL, email TEXT NOT NULL UNIQUE COLLATE NOCASE,
       pw_hash TEXT NOT NULL, is_admin INTEGER NOT NULL DEFAULT 0, created_at INTEGER NOT NULL,
       must_change INTEGER NOT NULL DEFAULT 0);
    CREATE TABLE IF NOT EXISTS sessions(
       token_hash TEXT PRIMARY KEY, user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
       created_at INTEGER NOT NULL, last_seen INTEGER NOT NULL);
    CREATE TABLE IF NOT EXISTS teams(
       id TEXT PRIMARY KEY, name TEXT NOT NULL, created_at INTEGER NOT NULL);
    CREATE TABLE IF NOT EXISTS team_members(
       team_id TEXT NOT NULL REFERENCES teams(id) ON DELETE CASCADE,
       user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
       role TEXT NOT NULL, PRIMARY KEY(team_id, user_id));
    CREATE INDEX IF NOT EXISTS team_members_by_user ON team_members(user_id);
    CREATE TABLE IF NOT EXISTS workspaces(
       id TEXT PRIMARY KEY, name TEXT NOT NULL, created_at INTEGER NOT NULL,
       team_id TEXT REFERENCES teams(id) ON DELETE CASCADE, private INTEGER NOT NULL DEFAULT 0);
    CREATE INDEX IF NOT EXISTS workspaces_by_team ON workspaces(team_id);
    CREATE TABLE IF NOT EXISTS workspace_members(
       workspace_id TEXT NOT NULL REFERENCES workspaces(id) ON DELETE CASCADE,
       user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
       role TEXT NOT NULL, PRIMARY KEY(workspace_id, user_id));
    CREATE INDEX IF NOT EXISTS workspace_members_by_user ON workspace_members(user_id);
    CREATE TABLE IF NOT EXISTS collections(
       id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL REFERENCES workspaces(id) ON DELETE CASCADE,
       name TEXT NOT NULL, data TEXT NOT NULL, rev INTEGER NOT NULL,
       updated_by TEXT NOT NULL DEFAULT '', updated_at INTEGER NOT NULL);
    CREATE INDEX IF NOT EXISTS collections_by_workspace ON collections(workspace_id);
    CREATE TABLE IF NOT EXISTS items(
       id TEXT PRIMARY KEY, collection_id TEXT NOT NULL REFERENCES collections(id) ON DELETE CASCADE,
       parent_id TEXT, name TEXT NOT NULL, sort REAL NOT NULL, data TEXT NOT NULL, rev INTEGER NOT NULL,
       updated_by TEXT NOT NULL DEFAULT '', updated_at INTEGER NOT NULL);
    CREATE INDEX IF NOT EXISTS items_collection ON items(collection_id);
    CREATE TABLE IF NOT EXISTS environments(
       id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL REFERENCES workspaces(id) ON DELETE CASCADE,
       name TEXT NOT NULL, data TEXT NOT NULL, rev INTEGER NOT NULL,
       updated_by TEXT NOT NULL DEFAULT '', updated_at INTEGER NOT NULL);
    CREATE INDEX IF NOT EXISTS environments_by_workspace ON environments(workspace_id);
    CREATE TABLE IF NOT EXISTS api_tokens(
       id TEXT PRIMARY KEY, token_hash TEXT NOT NULL UNIQUE,
       user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
       name TEXT NOT NULL, created_at INTEGER NOT NULL, last_used INTEGER NOT NULL DEFAULT 0);
    CREATE INDEX IF NOT EXISTS api_tokens_user ON api_tokens(user_id);
    -- AI tools (MCP clients) seen per token: the name they send when they connect.
    CREATE TABLE IF NOT EXISTS ai_clients(
       token_id TEXT NOT NULL REFERENCES api_tokens(id) ON DELETE CASCADE,
       client TEXT NOT NULL, version TEXT NOT NULL DEFAULT '', last_seen INTEGER NOT NULL,
       PRIMARY KEY(token_id, client));
    CREATE TABLE IF NOT EXISTS invites(
       id TEXT PRIMARY KEY, token_hash TEXT NOT NULL UNIQUE,
       team_id TEXT NOT NULL REFERENCES teams(id) ON DELETE CASCADE,
       role TEXT NOT NULL, created_by TEXT NOT NULL, created_at INTEGER NOT NULL,
       expires_at INTEGER NOT NULL, max_uses INTEGER NOT NULL, uses INTEGER NOT NULL DEFAULT 0,
       created_by_id TEXT REFERENCES users(id) ON DELETE CASCADE);
    CREATE INDEX IF NOT EXISTS invites_by_team ON invites(team_id);
    CREATE TABLE IF NOT EXISTS team_left(
       team_id TEXT NOT NULL REFERENCES teams(id) ON DELETE CASCADE,
       user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
       at INTEGER NOT NULL, PRIMARY KEY(team_id, user_id));
    CREATE TABLE IF NOT EXISTS settings(key TEXT PRIMARY KEY, value TEXT NOT NULL);
    CREATE TABLE IF NOT EXISTS notices(
       id INTEGER PRIMARY KEY AUTOINCREMENT,
       workspace_id TEXT NOT NULL REFERENCES workspaces(id) ON DELETE CASCADE,
       user_id TEXT NOT NULL, user_name TEXT NOT NULL, body TEXT NOT NULL,
       item_id TEXT, item_label TEXT NOT NULL DEFAULT '', created_at INTEGER NOT NULL);
    CREATE INDEX IF NOT EXISTS notices_by_workspace ON notices(workspace_id, id);
    CREATE TABLE IF NOT EXISTS versions(
       id INTEGER PRIMARY KEY AUTOINCREMENT,
       workspace_id TEXT NOT NULL REFERENCES workspaces(id) ON DELETE CASCADE,
       kind TEXT NOT NULL, doc_id TEXT NOT NULL, name TEXT NOT NULL, action TEXT NOT NULL,
       data TEXT NOT NULL, rev INTEGER NOT NULL, by_name TEXT NOT NULL, at INTEGER NOT NULL);
    CREATE INDEX IF NOT EXISTS versions_by_doc ON versions(doc_id, id);
    CREATE INDEX IF NOT EXISTS versions_by_workspace ON versions(workspace_id, id);
    CREATE TABLE IF NOT EXISTS audit(
       id INTEGER PRIMARY KEY AUTOINCREMENT, at INTEGER NOT NULL, actor TEXT NOT NULL,
       ip TEXT NOT NULL DEFAULT '', action TEXT NOT NULL, target TEXT NOT NULL DEFAULT '');
    CREATE TABLE IF NOT EXISTS collection_roles(
       collection_id TEXT NOT NULL REFERENCES collections(id) ON DELETE CASCADE,
       user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
       role TEXT NOT NULL, PRIMARY KEY(collection_id, user_id));
    CREATE INDEX IF NOT EXISTS collection_roles_by_user ON collection_roles(user_id);
    CREATE TABLE IF NOT EXISTS spec_links(
       collection_id TEXT PRIMARY KEY REFERENCES collections(id) ON DELETE CASCADE,
       url TEXT NOT NULL, insecure INTEGER NOT NULL DEFAULT 0, synced_at INTEGER NOT NULL);
    CREATE TABLE IF NOT EXISTS mocks(
       collection_id TEXT PRIMARY KEY REFERENCES collections(id) ON DELETE CASCADE,
       token TEXT NOT NULL UNIQUE, created_by TEXT NOT NULL, created_at INTEGER NOT NULL);
    CREATE TABLE IF NOT EXISTS share_links(
       collection_id TEXT PRIMARY KEY REFERENCES collections(id) ON DELETE CASCADE,
       token TEXT NOT NULL UNIQUE, created_by TEXT NOT NULL, created_at INTEGER NOT NULL);
    CREATE TABLE IF NOT EXISTS forks(
       collection_id TEXT PRIMARY KEY REFERENCES collections(id) ON DELETE CASCADE,
       source_id TEXT NOT NULL, map TEXT NOT NULL, at INTEGER NOT NULL);
    CREATE INDEX IF NOT EXISTS forks_by_source ON forks(source_id);
    CREATE TABLE IF NOT EXISTS comments(
       id INTEGER PRIMARY KEY AUTOINCREMENT,
       workspace_id TEXT NOT NULL REFERENCES workspaces(id) ON DELETE CASCADE,
       doc_id TEXT NOT NULL, user_id TEXT NOT NULL, user_name TEXT NOT NULL,
       body TEXT NOT NULL, at INTEGER NOT NULL, edited_at INTEGER NOT NULL DEFAULT 0);
    CREATE INDEX IF NOT EXISTS comments_by_doc ON comments(doc_id, id);
    CREATE INDEX IF NOT EXISTS comments_by_workspace ON comments(workspace_id);
    CREATE TABLE IF NOT EXISTS notice_reads(
       workspace_id TEXT NOT NULL REFERENCES workspaces(id) ON DELETE CASCADE,
       user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
       last_read INTEGER NOT NULL, PRIMARY KEY(workspace_id, user_id));
    CREATE TABLE IF NOT EXISTS totp(
       user_id TEXT PRIMARY KEY REFERENCES users(id) ON DELETE CASCADE,
       secret TEXT NOT NULL, enabled INTEGER NOT NULL DEFAULT 0, last_step INTEGER NOT NULL DEFAULT 0);
    CREATE TABLE IF NOT EXISTS packages(
       workspace_id TEXT NOT NULL REFERENCES workspaces(id) ON DELETE CASCADE,
       name TEXT NOT NULL, code TEXT NOT NULL, updated_by TEXT NOT NULL DEFAULT '', updated_at INTEGER NOT NULL,
       PRIMARY KEY(workspace_id, name));
    CREATE TABLE IF NOT EXISTS monitors(
       collection_id TEXT PRIMARY KEY REFERENCES collections(id) ON DELETE CASCADE,
       workspace_id TEXT NOT NULL REFERENCES workspaces(id) ON DELETE CASCADE,
       environment_id TEXT NOT NULL DEFAULT '', every_min INTEGER NOT NULL, enabled INTEGER NOT NULL DEFAULT 1,
       next_run INTEGER NOT NULL, last_run INTEGER NOT NULL DEFAULT 0, last_ok INTEGER NOT NULL DEFAULT 1,
       last_report TEXT NOT NULL DEFAULT '', created_by TEXT NOT NULL DEFAULT '');";

pub fn open(path: &str) -> rusqlite::Result<Connection> {
    let mut c = Connection::open(path)?;
    c.execute_batch(
        "PRAGMA journal_mode=WAL;
         PRAGMA synchronous=NORMAL;
         PRAGMA foreign_keys=ON;
         PRAGMA busy_timeout=5000;",
    )?;
    if has_column(&c, "teams", "personal")? {
        // One consistent copy of the old data, kept next to the database, before it changes shape.
        let backup = format!("{path}.before-workspaces");
        keep_copy(&c, path, &backup)?;
        teams_to_workspaces(&mut c)?;
    }
    c.execute_batch(SCHEMA)?;
    c.execute_batch(crate::chat::SCHEMA)?;
    c.execute_batch(crate::snippets::SCHEMA)?;
    if !has_column(&c, "chat_channels", "team_id")? {
        // chat moves from workspaces to teams: one consistent copy of the old data first
        keep_copy(&c, path, &format!("{path}.before-team-chat"))?;
        crate::chat::to_team_chat(&c)?;
    }
    c.execute_batch("CREATE INDEX IF NOT EXISTS chat_channels_by_team ON chat_channels(team_id);")?;
    crate::chat::merge(&c)?;
    c.execute_batch(crate::reset::SCHEMA)?;
    if !has_column(&c, "users", "must_change")? {
        c.execute_batch("ALTER TABLE users ADD COLUMN must_change INTEGER NOT NULL DEFAULT 0;")?;
    }
    // Links made before this column exist without a known maker: they work until they expire.
    if !has_column(&c, "invites", "created_by_id")? {
        c.execute_batch("ALTER TABLE invites ADD COLUMN created_by_id TEXT REFERENCES users(id) ON DELETE CASCADE;")?;
    }
    // Published documentation: the environment whose web addresses fill in {{baseUrl}} and the like
    if !has_column(&c, "share_links", "environment_id")? {
        c.execute_batch("ALTER TABLE share_links ADD COLUMN environment_id TEXT;")?;
    }
    Ok(c)
}

/// Save a whole copy of the database at `backup` before it changes shape (once: an existing copy is kept).
fn keep_copy(c: &Connection, path: &str, backup: &str) -> rusqlite::Result<()> {
    if path == ":memory:" || std::path::Path::new(backup).exists() {
        return Ok(());
    }
    // Under another name until it is whole: a copy cut short (full disk, power loss)
    // must never pass for the backup on the next start.
    let partial = format!("{backup}.partial");
    let _ = std::fs::remove_file(&partial);
    c.execute("VACUUM INTO ?1", [&partial])?;
    std::fs::rename(&partial, backup).map_err(|e| {
        rusqlite::Error::SqliteFailure(rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_CANTOPEN), Some(format!("can't keep a copy of the old data at {backup}: {e}")))
    })
}

fn has_column(c: &Connection, table: &str, column: &str) -> rusqlite::Result<bool> {
    c.query_row("SELECT COUNT(*) FROM pragma_table_info(?1) WHERE name=?2", [table, column], |r| r.get::<_, i64>(0)).map(|n| n > 0)
}

/// Early builds had no workspaces: a "team" was one shared space with members. Now a team is a group of people that
/// owns any number of workspaces. Each old shared team becomes a team with one workspace of
/// the same name, open to the whole team, and keeps its id (so open tabs and links still
/// work); its members become team members with the roles they had. Personal ones become
/// personal workspaces. All or nothing: a failure leaves the old database as it was.
fn teams_to_workspaces(c: &mut Connection) -> rusqlite::Result<()> {
    let tx = c.transaction()?;
    tx.execute_batch(
        // (the very first builds had no invite links yet: an empty table lets the rest run)
        "CREATE TABLE IF NOT EXISTS invites(
            id TEXT PRIMARY KEY, token_hash TEXT NOT NULL UNIQUE,
            team_id TEXT NOT NULL REFERENCES teams(id) ON DELETE CASCADE,
            role TEXT NOT NULL, created_by TEXT NOT NULL, created_at INTEGER NOT NULL,
            expires_at INTEGER NOT NULL, max_uses INTEGER NOT NULL, uses INTEGER NOT NULL DEFAULT 0);
         ALTER TABLE teams RENAME TO workspaces;
         ALTER TABLE team_members RENAME TO workspace_members;
         ALTER TABLE workspace_members RENAME COLUMN team_id TO workspace_id;
         ALTER TABLE collections RENAME COLUMN team_id TO workspace_id;
         ALTER TABLE environments RENAME COLUMN team_id TO workspace_id;
         DROP INDEX IF EXISTS team_members_user;
         DROP INDEX IF EXISTS collections_team;
         DROP INDEX IF EXISTS environments_team;
         DROP INDEX IF EXISTS invites_team;
         CREATE TABLE teams(id TEXT PRIMARY KEY, name TEXT NOT NULL, created_at INTEGER NOT NULL);
         CREATE TABLE team_members(
            team_id TEXT NOT NULL REFERENCES teams(id) ON DELETE CASCADE,
            user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
            role TEXT NOT NULL, PRIMARY KEY(team_id, user_id));
         INSERT INTO teams(id,name,created_at) SELECT id,name,created_at FROM workspaces WHERE personal=0;
         INSERT INTO team_members(team_id,user_id,role)
            SELECT m.workspace_id,m.user_id,m.role FROM workspace_members m
            JOIN workspaces w ON w.id=m.workspace_id WHERE w.personal=0;
         DELETE FROM workspace_members WHERE workspace_id IN (SELECT id FROM workspaces WHERE personal=0);
         ALTER TABLE workspaces ADD COLUMN team_id TEXT REFERENCES teams(id) ON DELETE CASCADE;
         ALTER TABLE workspaces ADD COLUMN private INTEGER NOT NULL DEFAULT 0;
         UPDATE workspaces SET team_id=id WHERE personal=0;
         ALTER TABLE workspaces DROP COLUMN personal;
         CREATE TABLE invites_new(
            id TEXT PRIMARY KEY, token_hash TEXT NOT NULL UNIQUE,
            team_id TEXT NOT NULL REFERENCES teams(id) ON DELETE CASCADE,
            role TEXT NOT NULL, created_by TEXT NOT NULL, created_at INTEGER NOT NULL,
            expires_at INTEGER NOT NULL, max_uses INTEGER NOT NULL, uses INTEGER NOT NULL DEFAULT 0);
         INSERT INTO invites_new(id,token_hash,team_id,role,created_by,created_at,expires_at,max_uses,uses)
            SELECT id,token_hash,team_id,role,created_by,created_at,expires_at,max_uses,uses FROM invites
            WHERE team_id IN (SELECT id FROM teams);
         DROP TABLE invites;
         ALTER TABLE invites_new RENAME TO invites;",
    )?;
    tx.commit()
}

// ---------- server-wide settings ----------

pub fn setting(c: &Connection, key: &str) -> rusqlite::Result<Option<String>> {
    c.query_row("SELECT value FROM settings WHERE key=?", [key], |r| r.get(0)).optional()
}

pub fn set_setting(c: &Connection, key: &str, value: &str) -> rusqlite::Result<()> {
    c.execute("INSERT INTO settings(key,value) VALUES(?1,?2) ON CONFLICT(key) DO UPDATE SET value=?2", [key, value])?;
    Ok(())
}

// ---------- users & sessions ----------

pub fn user_count(c: &Connection) -> rusqlite::Result<i64> {
    c.query_row("SELECT COUNT(*) FROM users", [], |r| r.get(0))
}

fn user_row(r: &Row) -> rusqlite::Result<User> {
    Ok(User { id: r.get(0)?, name: r.get(1)?, email: r.get(2)?, is_admin: r.get::<_, i64>(3)? != 0 })
}

/// A new account with its own personal workspace. `must_change`: someone else chose the
/// password, so the person is asked to set their own at first sign-in.
pub fn create_user(c: &Connection, name: &str, email: &str, pw_hash: &str, is_admin: bool, must_change: bool) -> rusqlite::Result<User> {
    let tx = c.unchecked_transaction()?;
    let user = insert_user(&tx, name, email, pw_hash, is_admin, must_change)?;
    tx.commit()?;
    Ok(user)
}

/// The account and its personal workspace, without a transaction of its own: for callers
/// that already hold one (an account must never exist without its workspace).
pub fn insert_user(c: &Connection, name: &str, email: &str, pw_hash: &str, is_admin: bool, must_change: bool) -> rusqlite::Result<User> {
    let id = new_id();
    c.execute(
        "INSERT INTO users(id,name,email,pw_hash,is_admin,created_at,must_change) VALUES(?,?,?,?,?,?,?)",
        params![id, name, email, pw_hash, is_admin as i64, now(), must_change as i64],
    )?;
    create_workspace(c, "My Workspace", None, false, Some(&id))?;
    Ok(User { id, name: name.into(), email: email.into(), is_admin })
}

pub fn must_change(c: &Connection, user_id: &str) -> rusqlite::Result<bool> {
    Ok(c.query_row("SELECT must_change FROM users WHERE id=?", [user_id], |r| r.get::<_, i64>(0)).optional()?.unwrap_or(0) != 0)
}

pub fn user_by_email(c: &Connection, email: &str) -> rusqlite::Result<Option<(User, String)>> {
    c.query_row("SELECT id,name,email,is_admin,pw_hash FROM users WHERE email=?", [email], |r| Ok((user_row(r)?, r.get(4)?)))
        .optional()
}

pub fn user_by_id(c: &Connection, id: &str) -> rusqlite::Result<Option<User>> {
    c.query_row("SELECT id,name,email,is_admin FROM users WHERE id=?", [id], user_row).optional()
}

pub fn list_users(c: &Connection) -> rusqlite::Result<Vec<User>> {
    let mut st = c.prepare("SELECT id,name,email,is_admin FROM users ORDER BY name COLLATE NOCASE")?;
    let rows = st.query_map([], user_row)?.collect();
    rows
}

/// Sessions unused for 30 days expire.
pub const SESSION_IDLE_SECS: i64 = 30 * 24 * 3600;

pub fn session_user(c: &Connection, token_hash: &str) -> rusqlite::Result<Option<User>> {
    let u = c
        .query_row(
            "SELECT u.id,u.name,u.email,u.is_admin FROM sessions s JOIN users u ON u.id=s.user_id
             WHERE s.token_hash=?1 AND s.last_seen > ?2",
            params![token_hash, now() - SESSION_IDLE_SECS],
            user_row,
        )
        .optional()?;
    if u.is_some() {
        // touch at most once a minute
        c.execute("UPDATE sessions SET last_seen=?1 WHERE token_hash=?2 AND last_seen < ?1 - 60", params![now(), token_hash])?;
        return Ok(u);
    }
    // Personal API tokens (MCP clients, scripts, CI) do not expire until revoked.
    let u = c
        .query_row(
            "SELECT u.id,u.name,u.email,u.is_admin FROM api_tokens t JOIN users u ON u.id=t.user_id WHERE t.token_hash=?1",
            params![token_hash],
            user_row,
        )
        .optional()?;
    if u.is_some() {
        c.execute("UPDATE api_tokens SET last_used=?1 WHERE token_hash=?2 AND last_used < ?1 - 60", params![now(), token_hash])?;
    }
    Ok(u)
}

// ---------- teams ----------

fn parse_role(s: Option<String>) -> Option<Role> {
    s.as_deref().and_then(Role::parse)
}

pub fn teams_of(c: &Connection, user_id: &str) -> rusqlite::Result<Vec<TeamInfo>> {
    let mut st = c.prepare(
        "SELECT t.id,t.name,m.role FROM team_members m JOIN teams t ON t.id=m.team_id
         WHERE m.user_id=? ORDER BY t.name COLLATE NOCASE",
    )?;
    let rows = st
        .query_map([user_id], |r| Ok(TeamInfo { id: r.get(0)?, name: r.get(1)?, role: parse_role(r.get(2)?).unwrap_or(Role::Viewer) }))?
        .collect();
    rows
}

pub fn team_name(c: &Connection, team_id: &str) -> rusqlite::Result<Option<String>> {
    c.query_row("SELECT name FROM teams WHERE id=?", [team_id], |r| r.get(0)).optional()
}

pub fn team_role(c: &Connection, team_id: &str, user_id: &str) -> rusqlite::Result<Option<Role>> {
    Ok(parse_role(c.query_row("SELECT role FROM team_members WHERE team_id=? AND user_id=?", [team_id, user_id], |r| r.get(0)).optional()?))
}

pub fn team_members(c: &Connection, team_id: &str) -> rusqlite::Result<Vec<Member>> {
    let mut st = c.prepare(
        "SELECT u.id,u.name,u.email,m.role FROM team_members m JOIN users u ON u.id=m.user_id
         WHERE m.team_id=? ORDER BY u.name COLLATE NOCASE",
    )?;
    let rows = st
        .query_map([team_id], |r| {
            Ok(Member { user_id: r.get(0)?, name: r.get(1)?, email: r.get(2)?, role: parse_role(r.get(3)?).unwrap_or(Role::Viewer), via_team: false })
        })?
        .collect();
    rows
}

/// Someone who left a team, or was removed from it, does not come back through an invite
/// link: a team admin adds them again (which forgets this).
pub fn mark_left(c: &Connection, team_id: &str, user_id: &str) -> rusqlite::Result<()> {
    c.execute("INSERT OR REPLACE INTO team_left(team_id,user_id,at) VALUES(?,?,?)", params![team_id, user_id, now()])?;
    Ok(())
}

pub fn forget_left(c: &Connection, team_id: &str, user_id: &str) -> rusqlite::Result<()> {
    c.execute("DELETE FROM team_left WHERE team_id=? AND user_id=?", [team_id, user_id])?;
    Ok(())
}

pub fn has_left(c: &Connection, team_id: &str, user_id: &str) -> rusqlite::Result<bool> {
    c.query_row("SELECT COUNT(*) FROM team_left WHERE team_id=? AND user_id=?", [team_id, user_id], |r| r.get::<_, i64>(0)).map(|n| n > 0)
}

/// An invite link carries its maker's authority. When the maker can no longer give that role
/// (`now` is their role in the team, `None` once they are out of it), the link goes too.
pub fn drop_invites_beyond(c: &Connection, team_id: &str, user_id: &str, now: Option<Role>) -> rusqlite::Result<()> {
    let mut st = c.prepare("SELECT id, role FROM invites WHERE team_id=? AND created_by_id=?")?;
    let mine: Vec<(String, String)> = st.query_map([team_id, user_id], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_, _>>()?;
    for (id, role) in mine {
        let link = Role::parse(&role).unwrap_or(Role::Owner);
        if !now.is_some_and(|r| r.can_manage() && r >= link) {
            c.execute("DELETE FROM invites WHERE id=?", [id])?;
        }
    }
    Ok(())
}

pub fn team_user_ids(c: &Connection, team_id: &str) -> rusqlite::Result<Vec<String>> {
    let mut st = c.prepare("SELECT user_id FROM team_members WHERE team_id=?")?;
    let rows = st.query_map([team_id], |r| r.get(0))?.collect();
    rows
}

// ---------- workspaces ----------

/// What a person may do in a workspace. Their own row counts when they were added to it by
/// name. In a team's workspace the team role counts too: for everyone when the workspace is
/// open to the team, and for the team's admins always (so a private workspace can never be
/// left with nobody to look after it). The higher of the two wins. Someone who is no longer
/// in the team has no access to its workspaces at all.
fn effective(own: Option<Role>, team: Option<Role>, in_team: bool, private: bool) -> Option<Role> {
    if !in_team {
        return own;
    }
    let team = team?;
    own.max((!private || team.can_manage()).then_some(team))
}

pub fn create_workspace(c: &Connection, name: &str, team_id: Option<&str>, private: bool, owner: Option<&str>) -> rusqlite::Result<String> {
    let id = new_id();
    c.execute(
        "INSERT INTO workspaces(id,name,created_at,team_id,private) VALUES(?,?,?,?,?)",
        params![id, name, now(), team_id, (private && team_id.is_some()) as i64],
    )?;
    if let Some(owner) = owner {
        c.execute("INSERT INTO workspace_members(workspace_id,user_id,role) VALUES(?,?,'owner')", params![id, owner])?;
    }
    Ok(id)
}

/// Every workspace the user can open, personal ones first.
pub fn workspaces_of(c: &Connection, user_id: &str) -> rusqlite::Result<Vec<WorkspaceInfo>> {
    let mut st = c.prepare(
        "SELECT w.id,w.name,w.team_id,w.private,
                (SELECT role FROM workspace_members WHERE workspace_id=w.id AND user_id=?1),
                (SELECT role FROM team_members WHERE team_id=w.team_id AND user_id=?1)
         FROM workspaces w
         WHERE w.id IN (SELECT workspace_id FROM workspace_members WHERE user_id=?1)
            OR w.team_id IN (SELECT team_id FROM team_members WHERE user_id=?1)
         ORDER BY w.team_id IS NOT NULL, w.created_at, w.name COLLATE NOCASE",
    )?;
    let rows = st.query_map([user_id], |r| {
        let team_id: Option<String> = r.get(2)?;
        let private = r.get::<_, i64>(3)? != 0;
        let Some(role) = effective(parse_role(r.get(4)?), parse_role(r.get(5)?), team_id.is_some(), private) else {
            return Ok(None);
        };
        Ok(Some(WorkspaceInfo { id: r.get(0)?, name: r.get(1)?, role, team_id, private }))
    })?;
    let mut out = vec![];
    for row in rows {
        out.extend(row?);
    }
    Ok(out)
}

/// (team id, private) of a workspace.
pub fn workspace_place(c: &Connection, workspace_id: &str) -> rusqlite::Result<Option<(Option<String>, bool)>> {
    c.query_row("SELECT team_id,private FROM workspaces WHERE id=?", [workspace_id], |r| Ok((r.get(0)?, r.get::<_, i64>(1)? != 0))).optional()
}

pub fn role_in(c: &Connection, workspace_id: &str, user_id: &str) -> rusqlite::Result<Option<Role>> {
    Ok(c
        .query_row(
            "SELECT w.team_id IS NOT NULL, w.private,
                    (SELECT role FROM workspace_members WHERE workspace_id=w.id AND user_id=?2),
                    (SELECT role FROM team_members WHERE team_id=w.team_id AND user_id=?2)
             FROM workspaces w WHERE w.id=?1",
            [workspace_id, user_id],
            |r| Ok(effective(parse_role(r.get(2)?), parse_role(r.get(3)?), r.get::<_, i64>(0)? != 0, r.get::<_, i64>(1)? != 0)),
        )
        .optional()?
        .flatten())
}

/// The role the person was given in this workspace by name (not through the team).
pub fn own_role(c: &Connection, workspace_id: &str, user_id: &str) -> rusqlite::Result<Option<Role>> {
    Ok(parse_role(
        c.query_row("SELECT role FROM workspace_members WHERE workspace_id=? AND user_id=?", [workspace_id, user_id], |r| r.get(0)).optional()?,
    ))
}

/// Everyone who can open the workspace, with what they may do there.
pub fn workspace_members(c: &Connection, workspace_id: &str) -> rusqlite::Result<Vec<Member>> {
    let mut st = c.prepare(
        "SELECT u.id,u.name,u.email,w.team_id IS NOT NULL,w.private,
                (SELECT role FROM workspace_members WHERE workspace_id=w.id AND user_id=u.id),
                (SELECT role FROM team_members WHERE team_id=w.team_id AND user_id=u.id)
         FROM workspaces w JOIN users u
           ON u.id IN (SELECT user_id FROM workspace_members WHERE workspace_id=w.id
                       UNION SELECT user_id FROM team_members WHERE team_id=w.team_id)
         WHERE w.id=?1 ORDER BY u.name COLLATE NOCASE",
    )?;
    let rows = st.query_map([workspace_id], |r| {
        let own = parse_role(r.get(5)?);
        let Some(role) = effective(own, parse_role(r.get(6)?), r.get::<_, i64>(3)? != 0, r.get::<_, i64>(4)? != 0) else {
            return Ok(None);
        };
        Ok(Some(Member { user_id: r.get(0)?, name: r.get(1)?, email: r.get(2)?, role, via_team: own.is_none() }))
    })?;
    let mut out = vec![];
    for row in rows {
        out.extend(row?);
    }
    Ok(out)
}

/// Ids of everyone who can open the workspace (who hears about changes to it).
pub fn access_ids(c: &Connection, workspace_id: &str) -> rusqlite::Result<Vec<String>> {
    Ok(workspace_members(c, workspace_id)?.into_iter().map(|m| m.user_id).collect())
}

/// How many personal workspaces the user has. Everyone keeps at least one.
pub fn personal_count(c: &Connection, user_id: &str) -> rusqlite::Result<i64> {
    c.query_row(
        "SELECT COUNT(*) FROM workspaces w JOIN workspace_members m ON m.workspace_id=w.id
         WHERE w.team_id IS NULL AND m.user_id=?",
        [user_id],
        |r| r.get(0),
    )
}

// ---------- team updates ----------

fn notice_row(r: &Row) -> rusqlite::Result<Notice> {
    Ok(Notice {
        id: r.get(0)?,
        workspace_id: r.get(1)?,
        user_id: r.get(2)?,
        user_name: r.get(3)?,
        body: r.get(4)?,
        item_id: r.get(5)?,
        item_label: r.get(6)?,
        at: r.get(7)?,
    })
}

/// Names are read from the account, so a renamed person shows their new name; the name
/// stored with the post is only used once the account is gone.
const NOTICE_COLS: &str = "n.id,n.workspace_id,n.user_id,COALESCE(u.name,n.user_name),n.body,n.item_id,n.item_label,n.created_at";

/// The newest `limit` posts (older than `before`, when given), oldest first.
pub fn notices(c: &Connection, workspace_id: &str, before: Option<i64>, limit: i64) -> rusqlite::Result<Vec<Notice>> {
    let mut st = c.prepare(&format!(
        "SELECT {NOTICE_COLS} FROM notices n LEFT JOIN users u ON u.id=n.user_id
         WHERE n.workspace_id=?1 AND n.id < ?2 ORDER BY n.id DESC LIMIT ?3"
    ))?;
    let mut rows: Vec<Notice> = st.query_map(params![workspace_id, before.unwrap_or(i64::MAX), limit], notice_row)?.collect::<Result<_, _>>()?;
    rows.reverse();
    Ok(rows)
}

/// Add a post; the feed keeps its newest `keep` posts. The author has read their own post.
pub fn add_notice(c: &Connection, workspace_id: &str, user: &User, body: &str, item_id: Option<&str>, item_label: &str, keep: i64) -> rusqlite::Result<Notice> {
    let tx = c.unchecked_transaction()?;
    let at = now();
    tx.execute(
        "INSERT INTO notices(workspace_id,user_id,user_name,body,item_id,item_label,created_at) VALUES(?,?,?,?,?,?,?)",
        params![workspace_id, user.id, user.name, body, item_id, item_label, at],
    )?;
    let id = tx.last_insert_rowid();
    tx.execute(
        "DELETE FROM notices WHERE workspace_id=?1 AND id <= COALESCE(
            (SELECT id FROM notices WHERE workspace_id=?1 ORDER BY id DESC LIMIT 1 OFFSET ?2), 0)",
        params![workspace_id, keep],
    )?;
    // Posting does not mark what others wrote meanwhile as read: only move the marker
    // when it already sat on the post just before this one.
    let prev: i64 = tx.query_row(
        "SELECT COALESCE(MAX(id),0) FROM notices WHERE workspace_id=?1 AND id < ?2",
        params![workspace_id, id],
        |r| r.get(0),
    )?;
    if last_read(&tx, workspace_id, &user.id)? >= prev {
        mark_read(&tx, workspace_id, &user.id, id)?;
    }
    tx.commit()?;
    Ok(Notice {
        id,
        workspace_id: workspace_id.into(),
        user_id: user.id.clone(),
        user_name: user.name.clone(),
        body: body.into(),
        item_id: item_id.map(Into::into),
        item_label: item_label.into(),
        at,
    })
}

/// (workspace id, author id) of a post.
pub fn notice_owner(c: &Connection, id: i64) -> rusqlite::Result<Option<(String, String)>> {
    c.query_row("SELECT workspace_id,user_id FROM notices WHERE id=?", [id], |r| Ok((r.get(0)?, r.get(1)?))).optional()
}

pub fn last_read(c: &Connection, workspace_id: &str, user_id: &str) -> rusqlite::Result<i64> {
    Ok(c.query_row("SELECT last_read FROM notice_reads WHERE workspace_id=? AND user_id=?", [workspace_id, user_id], |r| r.get(0)).optional()?.unwrap_or(0))
}

/// Remember how far the user has read. Never moves backwards, never past the newest post.
pub fn mark_read(c: &Connection, workspace_id: &str, user_id: &str, last_id: i64) -> rusqlite::Result<()> {
    c.execute(
        "INSERT INTO notice_reads(workspace_id,user_id,last_read)
         VALUES(?1,?2,MIN(?3,(SELECT COALESCE(MAX(id),0) FROM notices WHERE workspace_id=?1)))
         ON CONFLICT(workspace_id,user_id) DO UPDATE SET last_read=MAX(last_read,excluded.last_read)",
        params![workspace_id, user_id, last_id],
    )?;
    Ok(())
}

/// Unread posts by other people, per workspace the user can open (workspaces with none are left out).
pub fn unread_counts(c: &Connection, user_id: &str) -> rusqlite::Result<std::collections::HashMap<String, i64>> {
    let mut out = std::collections::HashMap::new();
    let mut st = c.prepare(
        "SELECT COUNT(*) FROM notices WHERE workspace_id=?1 AND user_id<>?2
         AND id > COALESCE((SELECT last_read FROM notice_reads WHERE workspace_id=?1 AND user_id=?2),0)",
    )?;
    for w in workspaces_of(c, user_id)? {
        let n: i64 = st.query_row([w.id.as_str(), user_id], |r| r.get(0))?;
        if n > 0 {
            out.insert(w.id, n);
        }
    }
    Ok(out)
}

// ---------- collections / items / environments ----------

fn collection_row(r: &Row) -> rusqlite::Result<Collection> {
    let data: String = r.get(3)?;
    let d: serde_json::Value = serde_json::from_str(&data).unwrap_or_default();
    Ok(Collection {
        id: r.get(0)?,
        workspace_id: r.get(1)?,
        name: r.get(2)?,
        description: d.get("description").and_then(|x| x.as_str()).unwrap_or("").to_string(),
        auth: d.get("auth").and_then(|a| serde_json::from_value(a.clone()).ok()).unwrap_or(Auth::None),
        variables: d.get("variables").and_then(|a| serde_json::from_value(a.clone()).ok()).unwrap_or_default(),
        pre_request_script: d.get("pre_request_script").and_then(|x| x.as_str()).unwrap_or("").to_string(),
        test_script: d.get("test_script").and_then(|x| x.as_str()).unwrap_or("").to_string(),
        rev: r.get(4)?,
        updated_by: r.get(5)?,
        updated_at: r.get(6)?,
    })
}

const COLLECTION_COLS: &str = "id,workspace_id,name,data,rev,updated_by,updated_at";
const ITEM_COLS: &str = "id,collection_id,parent_id,name,sort,data,rev,updated_by,updated_at";
const ENV_COLS: &str = "id,workspace_id,name,data,rev,updated_by,updated_at";

fn item_row(r: &Row) -> rusqlite::Result<Item> {
    let data: String = r.get(5)?;
    Ok(Item {
        id: r.get(0)?,
        collection_id: r.get(1)?,
        parent_id: r.get(2)?,
        name: r.get(3)?,
        sort: r.get(4)?,
        data: serde_json::from_str(&data).unwrap_or_else(|_| ItemData::Request(RequestData::default())),
        rev: r.get(6)?,
        updated_by: r.get(7)?,
        updated_at: r.get(8)?,
    })
}

fn env_row(r: &Row) -> rusqlite::Result<Environment> {
    let data: String = r.get(3)?;
    Ok(Environment {
        id: r.get(0)?,
        workspace_id: r.get(1)?,
        name: r.get(2)?,
        variables: serde_json::from_str(&data).unwrap_or_default(),
        rev: r.get(4)?,
        updated_by: r.get(5)?,
        updated_at: r.get(6)?,
    })
}

pub fn collection_data(c: &Collection) -> String {
    let mut d = json!({ "description": c.description, "auth": c.auth, "variables": c.variables });
    // only stored when there are any: older rows stay the same
    if !c.pre_request_script.is_empty() {
        d["pre_request_script"] = json!(c.pre_request_script);
    }
    if !c.test_script.is_empty() {
        d["test_script"] = json!(c.test_script);
    }
    d.to_string()
}

pub fn snapshot(c: &Connection, workspace_id: &str) -> rusqlite::Result<Snapshot> {
    let mut st = c.prepare(&format!("SELECT {COLLECTION_COLS} FROM collections WHERE workspace_id=? ORDER BY name COLLATE NOCASE"))?;
    let collections: Vec<Collection> = st.query_map([workspace_id], collection_row)?.collect::<Result<_, _>>()?;
    let mut st = c.prepare(&format!(
        "SELECT i.{} FROM items i JOIN collections c ON c.id=i.collection_id WHERE c.workspace_id=? ORDER BY i.sort",
        ITEM_COLS.replace(',', ",i.")
    ))?;
    let items: Vec<Item> = st.query_map([workspace_id], item_row)?.collect::<Result<_, _>>()?;
    let mut st = c.prepare(&format!("SELECT {ENV_COLS} FROM environments WHERE workspace_id=? ORDER BY name COLLATE NOCASE"))?;
    let environments: Vec<Environment> = st.query_map([workspace_id], env_row)?.collect::<Result<_, _>>()?;
    Ok(Snapshot { collections, items, environments })
}

pub fn get_collection(c: &Connection, id: &str) -> rusqlite::Result<Option<Collection>> {
    c.query_row(&format!("SELECT {COLLECTION_COLS} FROM collections WHERE id=?"), [id], collection_row).optional()
}

pub fn get_item(c: &Connection, id: &str) -> rusqlite::Result<Option<Item>> {
    c.query_row(&format!("SELECT {ITEM_COLS} FROM items WHERE id=?"), [id], item_row).optional()
}

pub fn get_env(c: &Connection, id: &str) -> rusqlite::Result<Option<Environment>> {
    c.query_row(&format!("SELECT {ENV_COLS} FROM environments WHERE id=?"), [id], env_row).optional()
}

pub fn collection_items(c: &Connection, collection_id: &str) -> rusqlite::Result<Vec<Item>> {
    let mut st = c.prepare(&format!("SELECT {ITEM_COLS} FROM items WHERE collection_id=? ORDER BY sort"))?;
    let rows = st.query_map([collection_id], item_row)?.collect();
    rows
}

/// Edits by the same person this close together fold into one version.
const FOLD_SECS: i64 = 600;
/// Versions kept per document.
const KEEP_VERSIONS: i64 = 50;

/// Adds a version (the whole document as JSON) to the history and the activity feed.
#[allow(clippy::too_many_arguments)]
/// Documents made before version history existed: on their first change, keep how they
/// looked until then (with its own author and time), so there is something to go back to.
fn baseline(c: &Connection, workspace_id: &str, kind: &str, doc_id: &str) -> rusqlite::Result<()> {
    let none: bool = c.query_row("SELECT NOT EXISTS(SELECT 1 FROM versions WHERE doc_id=?1)", [doc_id], |r| r.get(0))?;
    if !none {
        return Ok(());
    }
    let old = match kind {
        "collection" => get_collection(c, doc_id)?.map(|x| (x.name.clone(), serde_json::to_string(&x), x.rev, x.updated_by.clone(), x.updated_at)),
        "environment" => get_env(c, doc_id)?.map(|x| (x.name.clone(), serde_json::to_string(&x), x.rev, x.updated_by.clone(), x.updated_at)),
        _ => get_item(c, doc_id)?.map(|x| (x.name.clone(), serde_json::to_string(&x), x.rev, x.updated_by.clone(), x.updated_at)),
    };
    if let Some((name, Ok(data), rev, by, at)) = old {
        // "base" never folds with the edit that follows
        c.execute(
            "INSERT INTO versions(workspace_id,kind,doc_id,name,action,data,rev,by_name,at) VALUES(?1,?2,?3,?4,'base',?5,?6,?7,?8)",
            params![workspace_id, kind, doc_id, name, data, rev, by, at],
        )?;
    }
    Ok(())
}

pub fn record_version(c: &Connection, workspace_id: &str, kind: &str, doc_id: &str, name: &str, data: &str, rev: i64, action: &str, by: &str) -> rusqlite::Result<()> {
    let t = now();
    if action == "update" {
        baseline(c, workspace_id, kind, doc_id)?;
        let last: Option<(i64, String, i64, String)> = c
            .query_row("SELECT id,by_name,at,action FROM versions WHERE doc_id=?1 ORDER BY id DESC LIMIT 1", [doc_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
            .optional()?;
        if let Some((id, who, at, act)) = last {
            if act == "update" && who == by && t - at < FOLD_SECS {
                c.execute("UPDATE versions SET name=?2,data=?3,rev=?4,at=?5 WHERE id=?1", params![id, name, data, rev, t])?;
                return Ok(());
            }
        }
    }
    c.execute(
        "INSERT INTO versions(workspace_id,kind,doc_id,name,action,data,rev,by_name,at) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9)",
        params![workspace_id, kind, doc_id, name, action, data, rev, by, t],
    )?;
    c.execute(
        "DELETE FROM versions WHERE doc_id=?1 AND id NOT IN (SELECT id FROM versions WHERE doc_id=?1 ORDER BY id DESC LIMIT ?2)",
        params![doc_id, KEEP_VERSIONS],
    )?;
    Ok(())
}

pub fn save_collection(c: &Connection, col: &Collection) -> rusqlite::Result<()> {
    save_collection_as(c, col, None)
}

/// `action` None: "create" or "update" from the revision.
pub fn save_collection_as(c: &Connection, col: &Collection, action: Option<&str>) -> rusqlite::Result<()> {
    let action = action.unwrap_or(if col.rev <= 1 { "create" } else { "update" });
    record_version(c, &col.workspace_id, "collection", &col.id, &col.name, &serde_json::to_string(col).unwrap_or_default(), col.rev, action, &col.updated_by)?;
    c.execute(
        "INSERT INTO collections(id,workspace_id,name,data,rev,updated_by,updated_at) VALUES(?1,?2,?3,?4,?5,?6,?7)
         ON CONFLICT(id) DO UPDATE SET name=?3,data=?4,rev=?5,updated_by=?6,updated_at=?7",
        params![col.id, col.workspace_id, col.name, collection_data(col), col.rev, col.updated_by, col.updated_at],
    )?;
    Ok(())
}

pub fn save_item(c: &Connection, it: &Item) -> rusqlite::Result<()> {
    save_item_as(c, it, None)
}

pub fn save_item_as(c: &Connection, it: &Item, action: Option<&str>) -> rusqlite::Result<()> {
    if let Some(wid) = c.query_row("SELECT workspace_id FROM collections WHERE id=?1", [&it.collection_id], |r| r.get::<_, String>(0)).optional()? {
        let action = action.unwrap_or(if it.rev <= 1 { "create" } else { "update" });
        let kind = if it.data.is_folder() { "folder" } else { "request" };
        // "quiet": the contents of a restored folder or collection (one entry for the whole)
        if action != "quiet" { record_version(c, &wid, kind, &it.id, &it.name, &serde_json::to_string(it).unwrap_or_default(), it.rev, action, &it.updated_by)?; }
    }
    c.execute(
        "INSERT INTO items(id,collection_id,parent_id,name,sort,data,rev,updated_by,updated_at) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9)
         ON CONFLICT(id) DO UPDATE SET collection_id=?2,parent_id=?3,name=?4,sort=?5,data=?6,rev=?7,updated_by=?8,updated_at=?9",
        params![
            it.id,
            it.collection_id,
            it.parent_id,
            it.name,
            it.sort,
            serde_json::to_string(&it.data).unwrap_or_default(),
            it.rev,
            it.updated_by,
            it.updated_at
        ],
    )?;
    Ok(())
}

pub fn save_env(c: &Connection, e: &Environment) -> rusqlite::Result<()> {
    save_env_as(c, e, None)
}

pub fn save_env_as(c: &Connection, e: &Environment, action: Option<&str>) -> rusqlite::Result<()> {
    let action = action.unwrap_or(if e.rev <= 1 { "create" } else { "update" });
    record_version(c, &e.workspace_id, "environment", &e.id, &e.name, &serde_json::to_string(e).unwrap_or_default(), e.rev, action, &e.updated_by)?;
    c.execute(
        "INSERT INTO environments(id,workspace_id,name,data,rev,updated_by,updated_at) VALUES(?1,?2,?3,?4,?5,?6,?7)
         ON CONFLICT(id) DO UPDATE SET name=?3,data=?4,rev=?5,updated_by=?6,updated_at=?7",
        params![e.id, e.workspace_id, e.name, serde_json::to_string(&e.variables).unwrap_or_default(), e.rev, e.updated_by, e.updated_at],
    )?;
    Ok(())
}

/// The item and every descendant (ids).
pub fn subtree_ids(items: &[Item], root: &str) -> Vec<String> {
    let mut out = vec![root.to_string()];
    let mut i = 0;
    while i < out.len() {
        let cur = out[i].clone();
        out.extend(items.iter().filter(|it| it.parent_id.as_deref() == Some(cur.as_str())).map(|it| it.id.clone()));
        i += 1;
        if out.len() > 100_000 {
            break;
        }
    }
    out
}

/// Insert an imported collection tree. Returns the new collection and its items.
pub fn insert_imported(c: &Connection, workspace_id: &str, imp: &ImportedCollection, by: &str) -> rusqlite::Result<(Collection, Vec<Item>)> {
    let col = Collection {
        id: new_id(),
        workspace_id: workspace_id.into(),
        name: imp.name.clone(),
        description: imp.description.clone(),
        auth: imp.auth.clone(),
        variables: imp.variables.clone(),
        pre_request_script: imp.pre_request_script.clone(),
        test_script: imp.test_script.clone(),
        rev: 1,
        updated_by: by.into(),
        updated_at: now(),
    };
    let mut items = vec![];
    fn walk(list: &[ImportedItem], parent: Option<&str>, col: &Collection, by: &str, out: &mut Vec<Item>) {
        for (i, it) in list.iter().enumerate() {
            let item = Item {
                id: new_id(),
                collection_id: col.id.clone(),
                parent_id: parent.map(|p| p.to_string()),
                name: it.name.clone(),
                sort: (i as f64 + 1.0) * 1024.0,
                data: it.data.clone(),
                rev: 1,
                updated_by: by.into(),
                updated_at: col.updated_at,
            };
            let id = item.id.clone();
            out.push(item);
            walk(&it.children, Some(&id), col, by, out);
        }
    }
    walk(&imp.items, None, &col, by, &mut items);
    let tx = c.unchecked_transaction()?;
    save_collection(&tx, &col)?;
    for it in &items {
        save_item(&tx, it)?;
    }
    tx.commit()?;
    Ok((col, items))
}

#[cfg(test)]
mod tests {
    use super::*;
    use Role::*;

    #[test]
    fn who_may_do_what_in_a_workspace() {
        // personal: only the people on it
        assert_eq!(effective(Some(Owner), None, false, false), Some(Owner));
        assert_eq!(effective(None, None, false, false), None);
        // open to the team: the team role, or a higher one given by name
        assert_eq!(effective(None, Some(Viewer), true, false), Some(Viewer));
        assert_eq!(effective(Some(Editor), Some(Viewer), true, false), Some(Editor));
        assert_eq!(effective(Some(Viewer), Some(Admin), true, false), Some(Admin));
        // private: the people added by name, and the team's admins
        assert_eq!(effective(None, Some(Editor), true, true), None);
        assert_eq!(effective(Some(Viewer), Some(Editor), true, true), Some(Viewer));
        assert_eq!(effective(None, Some(Admin), true, true), Some(Admin));
        // no longer in the team: nothing, whatever row was left behind
        assert_eq!(effective(Some(Owner), None, true, false), None);
    }

    /// The schema of early builds, when a "team" was one shared space with members.
    const V1: &str = "
        CREATE TABLE users(id TEXT PRIMARY KEY, name TEXT NOT NULL, email TEXT NOT NULL UNIQUE COLLATE NOCASE,
            pw_hash TEXT NOT NULL, is_admin INTEGER NOT NULL DEFAULT 0, created_at INTEGER NOT NULL);
        CREATE TABLE sessions(token_hash TEXT PRIMARY KEY, user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
            created_at INTEGER NOT NULL, last_seen INTEGER NOT NULL);
        CREATE TABLE teams(id TEXT PRIMARY KEY, name TEXT NOT NULL, personal INTEGER NOT NULL DEFAULT 0, created_at INTEGER NOT NULL);
        CREATE TABLE team_members(team_id TEXT NOT NULL REFERENCES teams(id) ON DELETE CASCADE,
            user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE, role TEXT NOT NULL, PRIMARY KEY(team_id, user_id));
        CREATE INDEX team_members_user ON team_members(user_id);
        CREATE TABLE collections(id TEXT PRIMARY KEY, team_id TEXT NOT NULL REFERENCES teams(id) ON DELETE CASCADE,
            name TEXT NOT NULL, data TEXT NOT NULL, rev INTEGER NOT NULL, updated_by TEXT NOT NULL DEFAULT '', updated_at INTEGER NOT NULL);
        CREATE INDEX collections_team ON collections(team_id);
        CREATE TABLE items(id TEXT PRIMARY KEY, collection_id TEXT NOT NULL REFERENCES collections(id) ON DELETE CASCADE,
            parent_id TEXT, name TEXT NOT NULL, sort REAL NOT NULL, data TEXT NOT NULL, rev INTEGER NOT NULL,
            updated_by TEXT NOT NULL DEFAULT '', updated_at INTEGER NOT NULL);
        CREATE INDEX items_collection ON items(collection_id);
        CREATE TABLE environments(id TEXT PRIMARY KEY, team_id TEXT NOT NULL REFERENCES teams(id) ON DELETE CASCADE,
            name TEXT NOT NULL, data TEXT NOT NULL, rev INTEGER NOT NULL, updated_by TEXT NOT NULL DEFAULT '', updated_at INTEGER NOT NULL);
        CREATE INDEX environments_team ON environments(team_id);
        CREATE TABLE api_tokens(id TEXT PRIMARY KEY, token_hash TEXT NOT NULL UNIQUE,
            user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE, name TEXT NOT NULL,
            created_at INTEGER NOT NULL, last_used INTEGER NOT NULL DEFAULT 0);
        CREATE INDEX api_tokens_user ON api_tokens(user_id);
        CREATE TABLE invites(id TEXT PRIMARY KEY, token_hash TEXT NOT NULL UNIQUE,
            team_id TEXT NOT NULL REFERENCES teams(id) ON DELETE CASCADE, role TEXT NOT NULL, created_by TEXT NOT NULL,
            created_at INTEGER NOT NULL, expires_at INTEGER NOT NULL, max_uses INTEGER NOT NULL, uses INTEGER NOT NULL DEFAULT 0);
        CREATE INDEX invites_team ON invites(team_id);
        INSERT INTO users VALUES('a','Alice','alice@example.com','x',1,1),('b','Bob','bob@example.com','x',0,1),('c','Carol','carol@example.com','x',0,1);
        INSERT INTO teams VALUES('pa','My Workspace',1,1),('pb','My Workspace',1,1),('pc','My Workspace',1,1),('t1','Backend',0,2);
        INSERT INTO team_members VALUES('pa','a','owner'),('pb','b','owner'),('pc','c','owner'),('t1','a','owner'),('t1','b','editor'),('t1','c','viewer');
        INSERT INTO collections VALUES('c1','pa','Mine','{}',1,'Alice',1),('c2','t1','Shop API','{}',3,'Bob',1);
        INSERT INTO items VALUES('i1','c2',NULL,'Login',1024.0,'{\"kind\":\"request\",\"method\":\"POST\",\"url\":\"{{base}}/login\"}',2,'Bob',1);
        INSERT INTO environments VALUES('e1','t1','Staging','[]',1,'Alice',1);
        INSERT INTO invites VALUES('v1','h','t1','editor','Alice',1,99999999999,25,0);";

    #[test]
    fn an_early_database_becomes_teams_with_workspaces() {
        let path = std::env::temp_dir().join(format!("apiferry-test-{}.db", new_id()));
        let p = path.to_string_lossy().to_string();
        Connection::open(&path).unwrap().execute_batch(V1).unwrap();

        // (a copy cut short by an earlier, failed start must not be taken for the backup)
        std::fs::write(format!("{p}.before-workspaces.partial"), b"half").unwrap();
        let c = open(&p).unwrap();
        let backup = format!("{p}.before-workspaces");
        assert!(!std::path::Path::new(&format!("{backup}.partial")).exists());
        let old = Connection::open(&backup).unwrap();
        let personal: i64 = old.query_row("SELECT COUNT(*) FROM teams WHERE personal=1", [], |r| r.get(0)).unwrap();
        assert_eq!(personal, 3, "a whole copy of the old data is kept");
        drop(old);
        let fk: i64 = c.query_row("SELECT COUNT(*) FROM pragma_foreign_key_check", [], |r| r.get(0)).unwrap();
        assert_eq!(fk, 0);

        // the shared team is now a team, with one workspace of the same name and id, open to the team
        let teams = teams_of(&c, "b").unwrap();
        assert_eq!(teams, vec![TeamInfo { id: "t1".into(), name: "Backend".into(), role: Editor }]);
        let ws = workspaces_of(&c, "b").unwrap();
        assert_eq!(ws.len(), 2);
        assert_eq!(ws[0], WorkspaceInfo { id: "pb".into(), name: "My Workspace".into(), role: Owner, team_id: None, private: false });
        assert_eq!(ws[1], WorkspaceInfo { id: "t1".into(), name: "Backend".into(), role: Editor, team_id: Some("t1".into()), private: false });
        assert_eq!(role_in(&c, "t1", "a").unwrap(), Some(Owner));
        assert_eq!(role_in(&c, "t1", "c").unwrap(), Some(Viewer));
        assert_eq!(role_in(&c, "pa", "b").unwrap(), None, "a personal workspace stays private");

        // nothing in the workspaces was lost
        let snap = snapshot(&c, "t1").unwrap();
        assert_eq!((snap.collections.len(), snap.items.len(), snap.environments.len()), (1, 1, 1));
        assert_eq!(snap.collections[0].rev, 3);
        assert_eq!(snapshot(&c, "pa").unwrap().collections[0].name, "Mine");
        let invite_team: String = c.query_row("SELECT t.name FROM invites i JOIN teams t ON t.id=i.team_id WHERE i.id='v1'", [], |r| r.get(0)).unwrap();
        assert_eq!(invite_team, "Backend");

        // a private workspace: its people, and the team's admins
        let secret = create_workspace(&c, "Payments", Some("t1"), true, Some("b")).unwrap();
        assert_eq!(role_in(&c, &secret, "b").unwrap(), Some(Owner));
        assert_eq!(role_in(&c, &secret, "a").unwrap(), Some(Owner), "team owners can always open it");
        assert_eq!(role_in(&c, &secret, "c").unwrap(), None);
        assert_eq!(workspaces_of(&c, "c").unwrap().len(), 2);
        let m = workspace_members(&c, &secret).unwrap();
        assert_eq!(m.iter().map(|m| (m.name.as_str(), m.via_team)).collect::<Vec<_>>(), vec![("Alice", true), ("Bob", false)]);
        assert_eq!(access_ids(&c, "t1").unwrap().len(), 3);

        // team updates: unread counts are per person and never include your own posts
        let alice = user_by_id(&c, "a").unwrap().unwrap();
        let n1 = add_notice(&c, "t1", &alice, "login now needs device_id", Some("i1"), "POST Login", 500).unwrap();
        assert_eq!(unread_counts(&c, "a").unwrap().get("t1"), None);
        assert_eq!(unread_counts(&c, "b").unwrap().get("t1"), Some(&1));
        mark_read(&c, "t1", "b", i64::MAX).unwrap();
        assert_eq!(last_read(&c, "t1", "b").unwrap(), n1.id, "the marker never passes the newest post");
        assert!(unread_counts(&c, "b").unwrap().is_empty());
        for i in 0..5 {
            add_notice(&c, "t1", &alice, &format!("post {i}"), None, "", 3).unwrap();
        }
        let list = notices(&c, "t1", None, 50).unwrap();
        assert_eq!(list.iter().map(|n| n.body.as_str()).collect::<Vec<_>>(), vec!["post 2", "post 3", "post 4"], "only the newest are kept");

        // opening again changes nothing
        drop(c);
        let c = open(&p).unwrap();
        assert_eq!(workspaces_of(&c, "a").unwrap().len(), 3);
        drop(c);
        for ext in ["", "-wal", "-shm", ".before-workspaces"] {
            let _ = std::fs::remove_file(format!("{p}{ext}"));
        }
    }

    /// The first builds had no invite links (and no API tokens) yet.
    #[test]
    fn the_first_builds_database_opens_too() {
        let path = std::env::temp_dir().join(format!("apiferry-test-{}.db", new_id()));
        let p = path.to_string_lossy().to_string();
        let old = Connection::open(&path).unwrap();
        old.execute_batch(V1).unwrap();
        old.execute_batch("DROP TABLE invites; DROP TABLE api_tokens;").unwrap();
        drop(old);
        let c = open(&p).unwrap();
        assert_eq!(teams_of(&c, "a").unwrap().len(), 1);
        assert_eq!(workspaces_of(&c, "a").unwrap().len(), 2);
        let links: i64 = c.query_row("SELECT COUNT(*) FROM invites WHERE created_by_id IS NULL", [], |r| r.get(0)).unwrap();
        assert_eq!(links, 0);
        drop(c);
        for ext in ["", "-wal", "-shm", ".before-workspaces"] {
            let _ = std::fs::remove_file(format!("{p}{ext}"));
        }
    }

    #[test]
    fn invite_links_follow_their_makers_role() {
        let c = open(":memory:").unwrap();
        let ann = create_user(&c, "Ann", "ann@example.com", "x", false, false).unwrap();
        c.execute_batch("INSERT INTO teams(id,name,created_at) VALUES('t','Team',1);").unwrap();
        c.execute("INSERT INTO team_members(team_id,user_id,role) VALUES('t',?,'admin')", [&ann.id]).unwrap();
        let link = |id: &str, role: &str| {
            c.execute(
                "INSERT INTO invites(id,token_hash,team_id,role,created_by,created_at,expires_at,max_uses,created_by_id) VALUES(?1,?1,'t',?2,'Ann',1,99999999999,25,?3)",
                [id, role, ann.id.as_str()],
            )
            .unwrap();
        };
        let left = || -> Vec<String> {
            let mut q = c.prepare("SELECT id FROM invites ORDER BY id").unwrap();
            let v = q.query_map([], |r| r.get(0)).unwrap().collect::<Result<_, _>>().unwrap();
            v
        };
        link("a-admin", "admin");
        link("b-editor", "editor");
        // still an admin: nothing goes
        drop_invites_beyond(&c, "t", &ann.id, Some(Admin)).unwrap();
        assert_eq!(left().len(), 2);
        // an editor can't invite at all: every link of theirs goes
        drop_invites_beyond(&c, "t", &ann.id, Some(Editor)).unwrap();
        assert!(left().is_empty());
        link("a-admin", "admin");
        drop_invites_beyond(&c, "t", &ann.id, None).unwrap();
        assert!(left().is_empty(), "out of the team: their links stop working");

        assert!(!has_left(&c, "t", &ann.id).unwrap());
        mark_left(&c, "t", &ann.id).unwrap();
        mark_left(&c, "t", &ann.id).unwrap();
        assert!(has_left(&c, "t", &ann.id).unwrap());
        forget_left(&c, "t", &ann.id).unwrap();
        assert!(!has_left(&c, "t", &ann.id).unwrap());
    }

    #[test]
    fn a_new_account_gets_a_personal_workspace() {
        let c = open(":memory:").unwrap();
        let u = create_user(&c, "Dana", "dana@example.com", "x", false, true).unwrap();
        assert!(must_change(&c, &u.id).unwrap());
        let ws = workspaces_of(&c, &u.id).unwrap();
        assert_eq!(ws.len(), 1);
        assert!(ws[0].personal() && ws[0].role == Owner);
        assert_eq!(personal_count(&c, &u.id).unwrap(), 1);
        assert!(teams_of(&c, &u.id).unwrap().is_empty());
    }
}

fn version_row(r: &Row, with_data: bool) -> rusqlite::Result<Version> {
    Ok(Version {
        id: r.get(0)?,
        workspace_id: r.get(1)?,
        kind: r.get(2)?,
        doc_id: r.get(3)?,
        name: r.get(4)?,
        action: r.get(5)?,
        rev: r.get(6)?,
        by: r.get(7)?,
        at: r.get(8)?,
        data: if with_data { serde_json::from_str(&r.get::<_, String>(9)?).unwrap_or_default() } else { serde_json::Value::Null },
    })
}

const VERSION_COLS: &str = "id,workspace_id,kind,doc_id,name,action,rev,by_name,at,data";

/// The workspace's activity, newest first.
pub fn activity(c: &Connection, workspace_id: &str, before: Option<i64>, limit: i64) -> rusqlite::Result<Vec<Version>> {
    let mut st = c.prepare(&format!("SELECT {VERSION_COLS} FROM versions WHERE workspace_id=?1 AND id<?2 AND action<>'base' ORDER BY id DESC LIMIT ?3"))?;
    let rows = st.query_map(params![workspace_id, before.unwrap_or(i64::MAX), limit], |r| version_row(r, false))?.collect();
    rows
}

/// One document's versions, newest first.
pub fn doc_history(c: &Connection, doc_id: &str) -> rusqlite::Result<Vec<Version>> {
    let mut st = c.prepare(&format!("SELECT {VERSION_COLS} FROM versions WHERE doc_id=?1 ORDER BY id DESC"))?;
    let rows = st.query_map([doc_id], |r| version_row(r, false))?.collect();
    rows
}

pub fn get_version(c: &Connection, id: i64) -> rusqlite::Result<Option<Version>> {
    c.query_row(&format!("SELECT {VERSION_COLS} FROM versions WHERE id=?1"), [id], |r| version_row(r, true)).optional()
}
