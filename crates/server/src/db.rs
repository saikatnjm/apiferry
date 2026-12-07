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

pub fn open(path: &str) -> rusqlite::Result<Connection> {
    let c = Connection::open(path)?;
    c.execute_batch(
        "PRAGMA journal_mode=WAL;
         PRAGMA synchronous=NORMAL;
         PRAGMA foreign_keys=ON;
         PRAGMA busy_timeout=5000;
         CREATE TABLE IF NOT EXISTS users(
            id TEXT PRIMARY KEY, name TEXT NOT NULL, email TEXT NOT NULL UNIQUE COLLATE NOCASE,
            pw_hash TEXT NOT NULL, is_admin INTEGER NOT NULL DEFAULT 0, created_at INTEGER NOT NULL);
         CREATE TABLE IF NOT EXISTS sessions(
            token_hash TEXT PRIMARY KEY, user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
            created_at INTEGER NOT NULL, last_seen INTEGER NOT NULL);
         CREATE TABLE IF NOT EXISTS teams(
            id TEXT PRIMARY KEY, name TEXT NOT NULL, personal INTEGER NOT NULL DEFAULT 0, created_at INTEGER NOT NULL);
         CREATE TABLE IF NOT EXISTS team_members(
            team_id TEXT NOT NULL REFERENCES teams(id) ON DELETE CASCADE,
            user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
            role TEXT NOT NULL, PRIMARY KEY(team_id, user_id));
         CREATE INDEX IF NOT EXISTS team_members_user ON team_members(user_id);
         CREATE TABLE IF NOT EXISTS collections(
            id TEXT PRIMARY KEY, team_id TEXT NOT NULL REFERENCES teams(id) ON DELETE CASCADE,
            name TEXT NOT NULL, data TEXT NOT NULL, rev INTEGER NOT NULL,
            updated_by TEXT NOT NULL DEFAULT '', updated_at INTEGER NOT NULL);
         CREATE INDEX IF NOT EXISTS collections_team ON collections(team_id);
         CREATE TABLE IF NOT EXISTS items(
            id TEXT PRIMARY KEY, collection_id TEXT NOT NULL REFERENCES collections(id) ON DELETE CASCADE,
            parent_id TEXT, name TEXT NOT NULL, sort REAL NOT NULL, data TEXT NOT NULL, rev INTEGER NOT NULL,
            updated_by TEXT NOT NULL DEFAULT '', updated_at INTEGER NOT NULL);
         CREATE INDEX IF NOT EXISTS items_collection ON items(collection_id);
         CREATE TABLE IF NOT EXISTS environments(
            id TEXT PRIMARY KEY, team_id TEXT NOT NULL REFERENCES teams(id) ON DELETE CASCADE,
            name TEXT NOT NULL, data TEXT NOT NULL, rev INTEGER NOT NULL,
            updated_by TEXT NOT NULL DEFAULT '', updated_at INTEGER NOT NULL);
         CREATE INDEX IF NOT EXISTS environments_team ON environments(team_id);
         CREATE TABLE IF NOT EXISTS api_tokens(
            id TEXT PRIMARY KEY, token_hash TEXT NOT NULL UNIQUE,
            user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
            name TEXT NOT NULL, created_at INTEGER NOT NULL, last_used INTEGER NOT NULL DEFAULT 0);
         CREATE INDEX IF NOT EXISTS api_tokens_user ON api_tokens(user_id);
         CREATE TABLE IF NOT EXISTS invites(
            id TEXT PRIMARY KEY, token_hash TEXT NOT NULL UNIQUE,
            team_id TEXT NOT NULL REFERENCES teams(id) ON DELETE CASCADE,
            role TEXT NOT NULL, created_by TEXT NOT NULL, created_at INTEGER NOT NULL,
            expires_at INTEGER NOT NULL, max_uses INTEGER NOT NULL, uses INTEGER NOT NULL DEFAULT 0);
         CREATE INDEX IF NOT EXISTS invites_team ON invites(team_id);",
    )?;
    Ok(c)
}

// ---------- users & sessions ----------

pub fn user_count(c: &Connection) -> rusqlite::Result<i64> {
    c.query_row("SELECT COUNT(*) FROM users", [], |r| r.get(0))
}

fn user_row(r: &Row) -> rusqlite::Result<User> {
    Ok(User { id: r.get(0)?, name: r.get(1)?, email: r.get(2)?, is_admin: r.get::<_, i64>(3)? != 0 })
}

pub fn create_user(c: &Connection, name: &str, email: &str, pw_hash: &str, is_admin: bool) -> rusqlite::Result<User> {
    let id = new_id();
    let tx = c.unchecked_transaction()?;
    tx.execute(
        "INSERT INTO users(id,name,email,pw_hash,is_admin,created_at) VALUES(?,?,?,?,?,?)",
        params![id, name, email, pw_hash, is_admin as i64, now()],
    )?;
    let team = new_id();
    tx.execute("INSERT INTO teams(id,name,personal,created_at) VALUES(?,?,1,?)", params![team, "My Workspace", now()])?;
    tx.execute("INSERT INTO team_members(team_id,user_id,role) VALUES(?,?,'owner')", params![team, id])?;
    tx.commit()?;
    Ok(User { id, name: name.into(), email: email.into(), is_admin })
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

pub fn teams_of(c: &Connection, user_id: &str) -> rusqlite::Result<Vec<TeamInfo>> {
    let mut st = c.prepare(
        "SELECT t.id,t.name,m.role,t.personal FROM team_members m JOIN teams t ON t.id=m.team_id
         WHERE m.user_id=? ORDER BY t.personal DESC, t.name COLLATE NOCASE",
    )?;
    let rows = st
        .query_map([user_id], |r| {
            Ok(TeamInfo {
                id: r.get(0)?,
                name: r.get(1)?,
                role: Role::parse(&r.get::<_, String>(2)?).unwrap_or(Role::Viewer),
                personal: r.get::<_, i64>(3)? != 0,
            })
        })?
        .collect();
    rows
}

pub fn role_in(c: &Connection, team_id: &str, user_id: &str) -> rusqlite::Result<Option<Role>> {
    Ok(c
        .query_row("SELECT role FROM team_members WHERE team_id=? AND user_id=?", [team_id, user_id], |r| r.get::<_, String>(0))
        .optional()?
        .and_then(|r| Role::parse(&r)))
}

pub fn members(c: &Connection, team_id: &str) -> rusqlite::Result<Vec<Member>> {
    let mut st = c.prepare(
        "SELECT u.id,u.name,u.email,m.role FROM team_members m JOIN users u ON u.id=m.user_id
         WHERE m.team_id=? ORDER BY u.name COLLATE NOCASE",
    )?;
    let rows = st
        .query_map([team_id], |r| {
            Ok(Member { user_id: r.get(0)?, name: r.get(1)?, email: r.get(2)?, role: Role::parse(&r.get::<_, String>(3)?).unwrap_or(Role::Viewer) })
        })?
        .collect();
    rows
}

pub fn member_ids(c: &Connection, team_id: &str) -> rusqlite::Result<Vec<String>> {
    let mut st = c.prepare("SELECT user_id FROM team_members WHERE team_id=?")?;
    let rows = st.query_map([team_id], |r| r.get(0))?.collect();
    rows
}

// ---------- collections / items / environments ----------

fn collection_row(r: &Row) -> rusqlite::Result<Collection> {
    let data: String = r.get(3)?;
    let d: serde_json::Value = serde_json::from_str(&data).unwrap_or_default();
    Ok(Collection {
        id: r.get(0)?,
        team_id: r.get(1)?,
        name: r.get(2)?,
        description: d.get("description").and_then(|x| x.as_str()).unwrap_or("").to_string(),
        auth: d.get("auth").and_then(|a| serde_json::from_value(a.clone()).ok()).unwrap_or(Auth::None),
        variables: d.get("variables").and_then(|a| serde_json::from_value(a.clone()).ok()).unwrap_or_default(),
        rev: r.get(4)?,
        updated_by: r.get(5)?,
        updated_at: r.get(6)?,
    })
}

const COLLECTION_COLS: &str = "id,team_id,name,data,rev,updated_by,updated_at";
const ITEM_COLS: &str = "id,collection_id,parent_id,name,sort,data,rev,updated_by,updated_at";
const ENV_COLS: &str = "id,team_id,name,data,rev,updated_by,updated_at";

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
        team_id: r.get(1)?,
        name: r.get(2)?,
        variables: serde_json::from_str(&data).unwrap_or_default(),
        rev: r.get(4)?,
        updated_by: r.get(5)?,
        updated_at: r.get(6)?,
    })
}

pub fn collection_data(c: &Collection) -> String {
    json!({ "description": c.description, "auth": c.auth, "variables": c.variables }).to_string()
}

pub fn snapshot(c: &Connection, team_id: &str) -> rusqlite::Result<Snapshot> {
    let mut st = c.prepare(&format!("SELECT {COLLECTION_COLS} FROM collections WHERE team_id=? ORDER BY name COLLATE NOCASE"))?;
    let collections: Vec<Collection> = st.query_map([team_id], collection_row)?.collect::<Result<_, _>>()?;
    let mut st = c.prepare(&format!(
        "SELECT i.{} FROM items i JOIN collections c ON c.id=i.collection_id WHERE c.team_id=? ORDER BY i.sort",
        ITEM_COLS.replace(',', ",i.")
    ))?;
    let items: Vec<Item> = st.query_map([team_id], item_row)?.collect::<Result<_, _>>()?;
    let mut st = c.prepare(&format!("SELECT {ENV_COLS} FROM environments WHERE team_id=? ORDER BY name COLLATE NOCASE"))?;
    let environments: Vec<Environment> = st.query_map([team_id], env_row)?.collect::<Result<_, _>>()?;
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

pub fn save_collection(c: &Connection, col: &Collection) -> rusqlite::Result<()> {
    c.execute(
        "INSERT INTO collections(id,team_id,name,data,rev,updated_by,updated_at) VALUES(?1,?2,?3,?4,?5,?6,?7)
         ON CONFLICT(id) DO UPDATE SET name=?3,data=?4,rev=?5,updated_by=?6,updated_at=?7",
        params![col.id, col.team_id, col.name, collection_data(col), col.rev, col.updated_by, col.updated_at],
    )?;
    Ok(())
}

pub fn save_item(c: &Connection, it: &Item) -> rusqlite::Result<()> {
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
    c.execute(
        "INSERT INTO environments(id,team_id,name,data,rev,updated_by,updated_at) VALUES(?1,?2,?3,?4,?5,?6,?7)
         ON CONFLICT(id) DO UPDATE SET name=?3,data=?4,rev=?5,updated_by=?6,updated_at=?7",
        params![e.id, e.team_id, e.name, serde_json::to_string(&e.variables).unwrap_or_default(), e.rev, e.updated_by, e.updated_at],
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
pub fn insert_imported(c: &Connection, team_id: &str, imp: &ImportedCollection, by: &str) -> rusqlite::Result<(Collection, Vec<Item>)> {
    let col = Collection {
        id: new_id(),
        team_id: team_id.into(),
        name: imp.name.clone(),
        description: imp.description.clone(),
        auth: imp.auth.clone(),
        variables: imp.variables.clone(),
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
