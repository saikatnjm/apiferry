//! Shared data model used by the server, the web UI and the desktop app.
use serde::{Deserialize, Serialize};

/// A key/value row (params, headers, form fields, variables).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct KV {
    pub key: String,
    pub value: String,
    #[serde(default = "yes")]
    pub enabled: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    /// Environment variables: Postman's "secret" type (values hidden on screen).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub secret: bool,
}

fn yes() -> bool {
    true
}

impl KV {
    pub fn new(key: impl Into<String>, value: impl Into<String>) -> Self {
        KV { key: key.into(), value: value.into(), enabled: true, description: String::new(), secret: false }
    }
    pub fn is_blank(&self) -> bool {
        self.key.is_empty() && self.value.is_empty() && self.description.is_empty()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ApiKeyIn {
    #[default]
    Header,
    Query,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
/// Read by hand in de.rs (same JSON shape).
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Auth {
    /// Use the auth of the parent folder / collection.
    #[default]
    Inherit,
    None,
    Bearer { token: String },
    Basic { username: String, password: String },
    ApiKey { key: String, value: String, #[serde(rename = "in")] location: ApiKeyIn },
    /// OAuth 2.0: "Get New Access Token" fetches the token; requests send it as a header.
    OAuth2 {
        /// client_credentials | password | authorization_code (kept from imports)
        #[serde(default)]
        grant: String,
        #[serde(default)]
        token_url: String,
        #[serde(default)]
        client_id: String,
        #[serde(default)]
        client_secret: String,
        #[serde(default)]
        scope: String,
        #[serde(default)]
        username: String,
        #[serde(default)]
        password: String,
        /// "header" (Basic auth) or "body"
        #[serde(default)]
        client_auth: String,
        /// "Bearer" when empty
        #[serde(default)]
        header_prefix: String,
        #[serde(default)]
        access_token: String,
    },
    /// HTTP Digest: the engine answers the server's 401 challenge.
    Digest {
        #[serde(default)]
        username: String,
        #[serde(default)]
        password: String,
    },
    /// AWS Signature Version 4, signed by the engine at send time.
    AwsV4 {
        #[serde(default)]
        access_key: String,
        #[serde(default)]
        secret_key: String,
        #[serde(default)]
        session_token: String,
        #[serde(default)]
        region: String,
        #[serde(default)]
        service: String,
    },
    /// An auth type this version can't send yet (Hawk, NTLM, ...): kept so nothing is lost.
    Other { kind: String, raw: serde_json::Value },
}

impl Auth {
    pub fn label(&self) -> &'static str {
        match self {
            Auth::Inherit => "Inherit auth from parent",
            Auth::None => "No Auth",
            Auth::Bearer { .. } => "Bearer Token",
            Auth::Basic { .. } => "Basic Auth",
            Auth::ApiKey { .. } => "API Key",
            Auth::OAuth2 { .. } => "OAuth 2.0",
            Auth::Digest { .. } => "Digest Auth",
            Auth::AwsV4 { .. } => "AWS Signature",
            Auth::Other { .. } => "Unsupported",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct FormField {
    pub key: String,
    pub value: String,
    #[serde(default = "yes")]
    pub enabled: bool,
    /// "text" or "file". For a file, `value` is the file name and `data` its bytes (base64),
    /// stored with the request so every teammate sends the same file.
    #[serde(default = "text_kind")]
    pub kind: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub data: String,
}

fn text_kind() -> String {
    "text".into()
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
/// Read by hand in de.rs (same JSON shape).
#[serde(tag = "mode", rename_all = "lowercase")]
pub enum Body {
    #[default]
    None,
    /// lang: json | text | xml | html | javascript
    Raw { text: String, lang: String },
    UrlEncoded { fields: Vec<KV> },
    FormData { fields: Vec<FormField> },
    GraphQl { query: String, variables: String },
    /// Postman's "binary": one file sent as the whole body (bytes as base64).
    Binary {
        #[serde(default)]
        file_name: String,
        #[serde(default)]
        data: String,
    },
}

impl Body {
    pub fn mode(&self) -> &'static str {
        match self {
            Body::None => "none",
            Body::Raw { .. } => "raw",
            Body::UrlEncoded { .. } => "urlencoded",
            Body::FormData { .. } => "formdata",
            Body::GraphQl { .. } => "graphql",
            Body::Binary { .. } => "binary",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RequestData {
    pub method: String,
    pub url: String,
    #[serde(default)]
    pub params: Vec<KV>,
    #[serde(default)]
    pub headers: Vec<KV>,
    #[serde(default)]
    pub auth: Auth,
    #[serde(default)]
    pub body: Body,
    #[serde(default)]
    pub description: String,
    /// Scripts are kept from imports; v1 does not run them.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub pre_request_script: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub test_script: String,
    /// No-code "post-response": after each send, copy values from the response into
    /// variables (e.g. a login's token into {{token}}).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub captures: Vec<Capture>,
    /// Saved responses ("Save as example"), as in Postman.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub examples: Vec<Example>,
    /// The request's Settings tab: None = the app's setting.
    #[serde(default, skip_serializing_if = "ReqSettings::is_default")]
    pub settings: ReqSettings,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ReqSettings {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ssl_verify: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub follow_redirects: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_ms: Option<u64>,
    /// Don't send or store cookie-jar cookies for this request.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub no_cookie_jar: bool,
    /// Socket.IO requests: the server's handshake path (empty = /socket.io).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub sio_path: String,
    /// Socket.IO requests: the event the composed message is sent as (empty = "message").
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub sio_event: String,
    /// Socket.IO requests: ask the server to acknowledge sent events.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub sio_ack: bool,
    /// MQTT requests: topics to subscribe to on connect, one per line. (The topic messages are
    /// published to is `sio_event`.)
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub mqtt_subs: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub mqtt_client: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub mqtt_user: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub mqtt_pass: String,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub mqtt_qos: u8,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub mqtt_retain: bool,
    /// gRPC requests: "package.Service/Method" and the service definition (.proto text;
    /// empty: ask the server through reflection).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub grpc_method: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub grpc_proto: String,
    /// Parts whose values stay on each person's own computer ("Only on this device").
    #[serde(default, skip_serializing_if = "crate::private::Private::is_empty")]
    pub private: crate::private::Private,
}

fn is_zero(n: &u8) -> bool {
    *n == 0
}

impl ReqSettings {
    pub fn is_default(&self) -> bool {
        *self == ReqSettings::default()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Example {
    pub name: String,
    pub status: u16,
    #[serde(default)]
    pub status_text: String,
    #[serde(default)]
    pub headers: Vec<(String, String)>,
    #[serde(default)]
    pub body: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Capture {
    /// Variable name, without braces.
    pub var: String,
    /// Where from: `body.data.token`, `body.items[0].id`, `header.X-Token`, `status`, `body`.
    pub from: String,
    #[serde(default = "yes")]
    pub enabled: bool,
}

impl Default for RequestData {
    fn default() -> Self {
        RequestData {
            method: "GET".into(),
            url: String::new(),
            params: vec![],
            headers: vec![],
            auth: Auth::Inherit,
            body: Body::None,
            description: String::new(),
            pre_request_script: String::new(),
            test_script: String::new(),
            captures: vec![],
            examples: vec![],
            settings: ReqSettings::default(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct FolderData {
    #[serde(default)]
    pub auth: Auth,
    #[serde(default)]
    pub description: String,
    /// Run before / after every request in the folder (Postman's folder scripts).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub pre_request_script: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub test_script: String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
/// Read by hand in de.rs (same JSON shape).
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum ItemData {
    Folder(FolderData),
    Request(RequestData),
}

impl ItemData {
    pub fn is_folder(&self) -> bool {
        matches!(self, ItemData::Folder(_))
    }
}

/// A folder or request inside a collection (stored flat, linked by parent_id).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Item {
    pub id: String,
    pub collection_id: String,
    pub parent_id: Option<String>,
    pub name: String,
    pub sort: f64,
    pub data: ItemData,
    pub rev: i64,
    #[serde(default)]
    pub updated_by: String,
    #[serde(default)]
    pub updated_at: i64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Collection {
    pub id: String,
    pub workspace_id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default = "no_auth")]
    pub auth: Auth,
    #[serde(default)]
    pub variables: Vec<KV>,
    /// Run before / after every request in the collection.
    #[serde(default)]
    pub pre_request_script: String,
    #[serde(default)]
    pub test_script: String,
    pub rev: i64,
    #[serde(default)]
    pub updated_by: String,
    #[serde(default)]
    pub updated_at: i64,
}

pub fn no_auth() -> Auth {
    Auth::None
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Environment {
    pub id: String,
    pub workspace_id: String,
    pub name: String,
    #[serde(default)]
    pub variables: Vec<KV>,
    pub rev: i64,
    #[serde(default)]
    pub updated_by: String,
    #[serde(default)]
    pub updated_at: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    Viewer,
    Editor,
    Admin,
    Owner,
}

impl Role {
    pub fn as_str(&self) -> &'static str {
        match self {
            Role::Viewer => "viewer",
            Role::Editor => "editor",
            Role::Admin => "admin",
            Role::Owner => "owner",
        }
    }
    pub fn parse(s: &str) -> Option<Role> {
        Some(match s {
            "viewer" => Role::Viewer,
            "editor" => Role::Editor,
            "admin" => Role::Admin,
            "owner" => Role::Owner,
            _ => return None,
        })
    }
    pub fn can_edit(&self) -> bool {
        *self >= Role::Editor
    }
    pub fn can_manage(&self) -> bool {
        *self >= Role::Admin
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct User {
    pub id: String,
    pub name: String,
    pub email: String,
    pub is_admin: bool,
}

/// A team: a group of people. A team owns any number of workspaces (like Postman).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TeamInfo {
    pub id: String,
    pub name: String,
    /// The signed-in user's role in the team.
    pub role: Role,
}

/// A workspace holds collections and environments. It is personal (only its owner),
/// or belongs to a team: open to the whole team, or private to the people added to it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WorkspaceInfo {
    pub id: String,
    pub name: String,
    /// The signed-in user's role in this workspace.
    pub role: Role,
    /// None: a personal workspace.
    #[serde(default)]
    pub team_id: Option<String>,
    /// In a team, but only for the people added to it.
    #[serde(default)]
    pub private: bool,
}

impl WorkspaceInfo {
    pub fn personal(&self) -> bool {
        self.team_id.is_none()
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Member {
    pub user_id: String,
    pub name: String,
    pub email: String,
    pub role: Role,
    /// Workspace member lists: access comes from the team, not from being added by name.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub via_team: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Me {
    pub user: User,
    pub workspaces: Vec<WorkspaceInfo>,
    #[serde(default)]
    pub teams: Vec<TeamInfo>,
    /// Team updates (the feed and its notifications) are switched on for this server.
    #[serde(default)]
    pub notices: bool,
    /// The account still has the password someone else chose for it.
    #[serde(default)]
    pub must_change: bool,
    /// No team yet: the server admins were asked to add this person to one.
    #[serde(default)]
    pub waiting_for_team: bool,
}

/// A post in a workspace's "Team updates" feed, optionally about one request.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Notice {
    pub id: i64,
    pub workspace_id: String,
    pub user_id: String,
    pub user_name: String,
    pub body: String,
    /// The request this is about (opens it on click).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item_id: Option<String>,
    /// That request as it was called when this was posted, e.g. "POST Login".
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub item_label: String,
    /// Unix seconds.
    pub at: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Snapshot {
    pub collections: Vec<Collection>,
    pub items: Vec<Item>,
    pub environments: Vec<Environment>,
}

/// A comment on a request, folder or collection.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Comment {
    pub id: i64,
    pub doc_id: String,
    pub user_id: String,
    pub user_name: String,
    pub body: String,
    pub at: i64,
    #[serde(default)]
    pub edited_at: i64,
}

/// One entry in a document's history and the workspace activity feed.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Version {
    pub id: i64,
    pub workspace_id: String,
    /// collection | folder | request | environment
    pub kind: String,
    pub doc_id: String,
    pub name: String,
    /// create | update | delete | restore
    pub action: String,
    pub rev: i64,
    pub by: String,
    pub at: i64,
    /// The document as it was (only when one version is asked for).
    #[serde(default, skip_serializing_if = "serde_json::Value::is_null")]
    pub data: serde_json::Value,
}

/// Real-time change pushed to every connected member of a workspace.
#[derive(Clone, Debug, PartialEq, Serialize)]
/// Read by hand in de.rs (same JSON shape).
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Event {
    CollectionUpserted { workspace_id: String, collection: Collection },
    CollectionDeleted { workspace_id: String, id: String },
    ItemUpserted { workspace_id: String, item: Item },
    ItemsDeleted { workspace_id: String, ids: Vec<String> },
    /// Many items at once (duplicating a folder).
    ItemsUpserted { workspace_id: String, items: Vec<Item> },
    EnvironmentUpserted { workspace_id: String, environment: Environment },
    EnvironmentDeleted { workspace_id: String, id: String },
    /// A whole collection arrived at once (import, duplicate).
    CollectionImported { workspace_id: String, collection: Collection, items: Vec<Item> },
    /// These people's teams, workspaces or roles changed: their clients refetch /api/me.
    TeamsChanged { user_ids: Vec<String> },
    /// Someone posted in the workspace's Team updates feed.
    NoticePosted { workspace_id: String, notice: Notice },
    NoticeDeleted { workspace_id: String, id: i64 },
    /// An admin changed a server-wide switch; sent to everyone.
    ServerSettings { notices: bool },
    /// How many "Forgot password?" requests wait for an admin; sent to admins only.
    ResetRequests { pending: u32 },
    /// Deleted documents came back (restore): clients stop ignoring these ids.
    Restored { workspace_id: String, ids: Vec<String> },
    /// A comment was added, edited or deleted on a document.
    CommentsChanged { workspace_id: String, doc_id: String, count: i64 },
    /// Someone's role on one collection changed: that person reloads their own.
    CollectionRolesChanged { workspace_id: String, user_id: String },    /// Team chat: a channel made or changed (`channel`), a message posted or edited
    /// (`message`), or a message deleted (`deleted`). `to`: only these people (a direct message).
    Chat {
        workspace_id: String,
        /// A team's channel: everyone in the team hears it.
        #[serde(default, skip_serializing_if = "String::is_empty")]
        team_id: String,
        #[serde(skip_serializing_if = "Vec::is_empty")]
        to: Vec<String>,
        channel_id: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        channel: Option<ChatChannel>,
        #[serde(skip_serializing_if = "Option::is_none")]
        message: Option<ChatMessage>,
        deleted: i64,
        /// Someone read the channel up to `read_to` (seen ticks in a direct message).
        #[serde(default, skip_serializing_if = "String::is_empty")]
        read_by: String,
        #[serde(default, skip_serializing_if = "zero_i64")]
        read_to: i64,
        /// A message pinned (its id) or unpinned (minus its id).
        #[serde(default, skip_serializing_if = "zero_i64")]
        pinned: i64,
    },
}

fn zero_i64(n: &i64) -> bool {
    *n == 0
}

/// A chat channel of a team (shared by its workspaces) or a personal workspace, or a direct message between two people.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ChatChannel {
    pub id: String,
    pub workspace_id: String,
    /// Empty for a direct message.
    pub name: String,
    /// A direct message: the two people's ids.
    pub members: Vec<String>,
    pub archived: bool,
    /// The newest message's id, and the reader's read marker and counts.
    pub last_id: i64,
    pub last_read: i64,
    pub unread: i64,
    pub mentions: i64,
    /// A team's channel (the same in all its workspaces); empty for a direct message or a personal
    /// workspace's channel.
    #[serde(default)]
    pub team_id: String,
    /// A direct message: how far the other person has read (seen ticks).
    pub peer_read: i64,
    /// The newest message, for the chat list: its text (a file's or card's name when it has
    /// none), who wrote it and when.
    pub last_body: String,
    pub last_user: String,
    pub last_at: i64,
}

/// A request, folder, collection or environment attached to a chat message.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ChatCard {
    /// request | folder | collection | environment | file | snippet
    /// (a snippet: `name` is its title, `mime` its language, `size` its number of lines)
    pub kind: String,
    pub id: String,
    pub name: String,
    pub method: String,
    /// A file: its size in bytes and type ("image/png").
    #[serde(skip_serializing_if = "zero_i64")]
    pub size: i64,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub mime: String,
}

/// A text snippet: code, a log, a response body. Its own thing (the `/snippets` API), shared into
/// a chat by a `snippet` card; who can read it follows the channel it was shared in.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Snippet {
    pub id: String,
    pub workspace_id: String,
    /// The chat channel it was shared in (readers of that channel can open it).
    pub channel_id: String,
    pub title: String,
    /// auto | json | javascript | xml | html | graphql | shell | sql | python | yaml | text ...
    pub lang: String,
    pub body: String,
    pub user_id: String,
    pub user_name: String,
    pub at: i64,
    pub lines: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ChatMessage {
    pub id: i64,
    pub channel_id: String,
    pub user_id: String,
    pub user_name: String,
    pub body: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub card: Option<ChatCard>,
    /// Ids of the people picked with `@`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub mentions: Vec<String>,
    pub at: i64,
    pub edited_at: i64,
}

impl Event {
    pub fn workspace_id(&self) -> Option<&str> {
        match self {
            Event::CollectionUpserted { workspace_id, .. }
            | Event::CollectionDeleted { workspace_id, .. }
            | Event::ItemUpserted { workspace_id, .. }
            | Event::ItemsDeleted { workspace_id, .. }
            | Event::ItemsUpserted { workspace_id, .. }
            | Event::EnvironmentUpserted { workspace_id, .. }
            | Event::EnvironmentDeleted { workspace_id, .. }
            | Event::CollectionImported { workspace_id, .. }
            | Event::NoticePosted { workspace_id, .. }
            | Event::NoticeDeleted { workspace_id, .. }
            | Event::Restored { workspace_id, .. }
            | Event::CommentsChanged { workspace_id, .. }
            | Event::CollectionRolesChanged { workspace_id, .. }
            | Event::Chat { workspace_id, .. } => Some(workspace_id),
            Event::TeamsChanged { .. } | Event::ServerSettings { .. } | Event::ResetRequests { .. } => None,
        }
    }
}

/// A fully resolved request, ready to go on the wire.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SendRequest {
    pub method: String,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: SendBody,
    #[serde(default)]
    pub insecure: bool,
    #[serde(default = "default_timeout")]
    pub timeout_ms: u64,
    #[serde(default = "yes")]
    pub follow_redirects: bool,
    /// Files: form-data file parts (with `body` Multipart), or the whole body (field None).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<SendFile>,
    /// Proxy and certificates (Settings): sent only when set.
    #[serde(default, skip_serializing_if = "NetConfig::is_default")]
    pub net: NetConfig,
    /// Signing the engine does when sending (Digest, AWS), with variables already resolved.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sign: Option<Sign>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Sign {
    Digest { username: String, password: String },
    Aws { access_key: String, secret_key: String, session_token: String, region: String, service: String },
}

/// Proxy and certificates, as in Postman's Settings > Proxy and Certificates.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(default)]
pub struct NetConfig {
    /// "" = the system proxy (HTTP_PROXY / HTTPS_PROXY), "none" = direct, else a proxy URL
    /// such as http://user:pass@proxy.local:3128
    pub proxy: String,
    /// Hosts that skip the custom proxy, comma separated (e.g. localhost,.corp.local)
    pub no_proxy: String,
    /// Client certificate and its private key (PEM) for this request's host.
    pub client_cert: String,
    pub client_key: String,
    /// Extra trusted CA certificates (PEM), for servers signed by an in-house CA.
    pub ca_pem: String,
}

impl NetConfig {
    pub fn is_default(&self) -> bool {
        *self == NetConfig::default()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SendFile {
    /// The form field name; None sends the file as the whole body.
    pub field: Option<String>,
    pub file_name: String,
    /// base64
    pub data: String,
}

/// A content type from a file name, for file uploads.
pub fn mime_for(name: &str) -> &'static str {
    let ext = name.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    match ext.as_str() {
        "json" => "application/json",
        "txt" | "log" => "text/plain",
        "csv" => "text/csv",
        "xml" => "application/xml",
        "html" | "htm" => "text/html",
        "pdf" => "application/pdf",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "zip" => "application/zip",
        _ => "application/octet-stream",
    }
}

fn default_timeout() -> u64 {
    60_000
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "data", rename_all = "lowercase")]
pub enum SendBody {
    #[default]
    None,
    Text(String),
    Form(Vec<(String, String)>),
    Multipart(Vec<(String, String)>),
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SendResponse {
    pub status: u16,
    pub status_text: String,
    pub headers: Vec<(String, String)>,
    /// UTF-8 body, or base64 when `body_is_base64`.
    pub body: String,
    pub body_is_base64: bool,
    pub size: u64,
    pub time_ms: u64,
    /// Where the time went (the desktop app and the server measure it).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timings: Option<Timings>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Timings {
    /// Looking up the host name (0 for an IP address).
    pub dns_ms: u64,
    /// From sending to the first byte of the response: connecting, TLS and the server's work.
    pub wait_ms: u64,
    /// Receiving the body.
    pub download_ms: u64,
}
