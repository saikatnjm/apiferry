//! Reading the tagged enums (Auth, Body, ItemData, Event) by hand, through a JSON value.
//!
//! serde's derived reader for `#[serde(tag = "...")]` enums buffers every value in its own
//! "Content" format and compiles a second reader for every nested type (Item, Collection,
//! RequestData...) on top of the one already built for JSON. In the WebAssembly bundle that is
//! tens of kilobytes. Reading a `serde_json::Value` and picking fields from it keeps one reader
//! per type. Writing (Serialize) still uses the derive: the JSON shape is unchanged.
use crate::model::*;
use serde::de::{DeserializeOwned, Error};
use serde::{Deserialize, Deserializer};
use serde_json::Value;

/// Parse JSON text into `T` through a `Value`, so every type's reader is the Value one.
/// The web app uses only this, never `serde_json::from_str::<T>`, to keep one copy of each.
pub fn from_json<T: DeserializeOwned>(text: &str) -> serde_json::Result<T> {
    serde_json::from_str::<Value>(text).and_then(from_value)
}

/// A `Value` as `T`, like `serde_json::from_value`, but a struct is read only from an object.
/// serde_json's own reader also accepts a struct written as an array, which this app never
/// sends: that second path was compiled for every type, about 100 KB of the WebAssembly code.
pub fn from_value<T: DeserializeOwned>(v: Value) -> serde_json::Result<T> {
    T::deserialize(Val(v))
}

type E = serde_json::Error;

struct Val(Value);

fn wrong<T>(v: &Value, what: &str) -> Result<T, E> {
    let kind = match v {
        Value::Null => "null",
        Value::Bool(_) => "a boolean",
        Value::Number(_) => "a number",
        Value::String(_) => "a string",
        Value::Array(_) => "an array",
        Value::Object(_) => "an object",
    };
    Err(E::custom(format!("expected {what}, found {kind}")))
}

struct Seq(std::vec::IntoIter<Value>);
struct Map(serde_json::map::IntoIter, Option<Value>);

impl<'de> serde::de::SeqAccess<'de> for Seq {
    type Error = E;
    fn next_element_seed<S: serde::de::DeserializeSeed<'de>>(&mut self, seed: S) -> Result<Option<S::Value>, E> {
        self.0.next().map(|v| seed.deserialize(Val(v))).transpose()
    }
    fn size_hint(&self) -> Option<usize> {
        Some(self.0.len())
    }
}

impl<'de> serde::de::MapAccess<'de> for Map {
    type Error = E;
    fn next_key_seed<K: serde::de::DeserializeSeed<'de>>(&mut self, seed: K) -> Result<Option<K::Value>, E> {
        match self.0.next() {
            Some((k, v)) => {
                self.1 = Some(v);
                seed.deserialize(Val(Value::String(k))).map(Some)
            }
            None => Ok(None),
        }
    }
    fn next_value_seed<V: serde::de::DeserializeSeed<'de>>(&mut self, seed: V) -> Result<V::Value, E> {
        seed.deserialize(Val(self.1.take().unwrap_or(Value::Null)))
    }
}

struct Variant(String, Option<Value>);

impl<'de> serde::de::EnumAccess<'de> for Variant {
    type Error = E;
    type Variant = Self;
    fn variant_seed<V: serde::de::DeserializeSeed<'de>>(self, seed: V) -> Result<(V::Value, Self), E> {
        let tag = seed.deserialize(Val(Value::String(self.0.clone())))?;
        Ok((tag, self))
    }
}

impl<'de> serde::de::VariantAccess<'de> for Variant {
    type Error = E;
    fn unit_variant(self) -> Result<(), E> {
        Ok(())
    }
    fn newtype_variant_seed<T: serde::de::DeserializeSeed<'de>>(self, seed: T) -> Result<T::Value, E> {
        seed.deserialize(Val(self.1.unwrap_or(Value::Null)))
    }
    fn tuple_variant<V: serde::de::Visitor<'de>>(self, _len: usize, visitor: V) -> Result<V::Value, E> {
        Val(self.1.unwrap_or(Value::Null)).deserialize_seq(visitor)
    }
    fn struct_variant<V: serde::de::Visitor<'de>>(self, _fields: &'static [&'static str], visitor: V) -> Result<V::Value, E> {
        Val(self.1.unwrap_or(Value::Null)).deserialize_map(visitor)
    }
}

impl<'de> Deserializer<'de> for Val {
    type Error = E;
    fn deserialize_any<V: serde::de::Visitor<'de>>(self, v: V) -> Result<V::Value, E> {
        match self.0 {
            Value::Null => v.visit_unit(),
            Value::Bool(b) => v.visit_bool(b),
            Value::Number(n) => match (n.as_u64(), n.as_i64()) {
                (Some(u), _) => v.visit_u64(u),
                (_, Some(i)) => v.visit_i64(i),
                _ => v.visit_f64(n.as_f64().unwrap_or(0.0)),
            },
            Value::String(s) => v.visit_string(s),
            Value::Array(a) => v.visit_seq(Seq(a.into_iter())),
            Value::Object(m) => v.visit_map(Map(m.into_iter(), None)),
        }
    }
    fn deserialize_option<V: serde::de::Visitor<'de>>(self, v: V) -> Result<V::Value, E> {
        match self.0 {
            Value::Null => v.visit_none(),
            other => v.visit_some(Val(other)),
        }
    }
    fn deserialize_newtype_struct<V: serde::de::Visitor<'de>>(self, _name: &'static str, v: V) -> Result<V::Value, E> {
        v.visit_newtype_struct(self)
    }
    fn deserialize_seq<V: serde::de::Visitor<'de>>(self, v: V) -> Result<V::Value, E> {
        match self.0 {
            Value::Array(a) => v.visit_seq(Seq(a.into_iter())),
            other => wrong(&other, "a list"),
        }
    }
    fn deserialize_tuple<V: serde::de::Visitor<'de>>(self, _len: usize, v: V) -> Result<V::Value, E> {
        self.deserialize_seq(v)
    }
    fn deserialize_tuple_struct<V: serde::de::Visitor<'de>>(self, _name: &'static str, _len: usize, v: V) -> Result<V::Value, E> {
        self.deserialize_seq(v)
    }
    fn deserialize_map<V: serde::de::Visitor<'de>>(self, v: V) -> Result<V::Value, E> {
        match self.0 {
            Value::Object(m) => v.visit_map(Map(m.into_iter(), None)),
            other => wrong(&other, "an object"),
        }
    }
    fn deserialize_struct<V: serde::de::Visitor<'de>>(self, _name: &'static str, _fields: &'static [&'static str], v: V) -> Result<V::Value, E> {
        self.deserialize_map(v)
    }
    fn deserialize_enum<V: serde::de::Visitor<'de>>(self, _name: &'static str, _variants: &'static [&'static str], v: V) -> Result<V::Value, E> {
        match self.0 {
            Value::String(s) => v.visit_enum(Variant(s, None)),
            Value::Object(m) if m.len() == 1 => {
                let (k, val) = m.into_iter().next().unwrap_or_default();
                v.visit_enum(Variant(k, Some(val)))
            }
            other => wrong(&other, "a name"),
        }
    }
    fn deserialize_ignored_any<V: serde::de::Visitor<'de>>(self, v: V) -> Result<V::Value, E> {
        v.visit_unit()
    }
    serde::forward_to_deserialize_any! {
        bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string bytes byte_buf unit unit_struct identifier
    }
}

/// A tagged object: its tag and the rest, ready to pick fields from.
struct Obj(Value);

impl Obj {
    fn read<'de, D: Deserializer<'de>>(d: D, tag: &str) -> Result<(String, Obj), D::Error> {
        let v = Value::deserialize(d)?;
        let t = v.get(tag).and_then(Value::as_str).ok_or_else(|| D::Error::missing_field(leak(tag)))?.to_string();
        Ok((t, Obj(v)))
    }
    /// A text field ("" when missing).
    fn s(&self, k: &str) -> String {
        self.0.get(k).and_then(Value::as_str).unwrap_or("").to_string()
    }
    /// A field that must be there.
    fn need<T: DeserializeOwned, E: Error>(&mut self, k: &str) -> Result<T, E> {
        match self.0.get_mut(k).map(Value::take) {
            Some(v) if !v.is_null() => from_value(v).map_err(|e| E::custom(format!("{k}: {e}"))),
            _ => Err(E::custom(format!("missing field `{k}`"))),
        }
    }
    /// A field that may be missing (its default then).
    fn opt<T: DeserializeOwned + Default, E: Error>(&mut self, k: &str) -> Result<T, E> {
        match self.0.get_mut(k).map(Value::take) {
            Some(v) if !v.is_null() => from_value(v).map_err(|e| E::custom(format!("{k}: {e}"))),
            _ => Ok(T::default()),
        }
    }
    /// The whole object as `T` (a newtype variant whose fields sit next to the tag).
    fn all<T: DeserializeOwned, E: Error>(self) -> Result<T, E> {
        from_value(self.0).map_err(E::custom)
    }
}

/// Tag names are a few fixed literals; serde's missing_field wants &'static str.
fn leak(tag: &str) -> &'static str {
    match tag {
        "type" => "type",
        "mode" => "mode",
        _ => "kind",
    }
}

fn unknown<E: Error>(tag: &str, what: &str) -> E {
    E::custom(format!("unknown {what} `{tag}`"))
}

impl<'de> Deserialize<'de> for Auth {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let (t, mut o) = Obj::read(d, "type")?;
        Ok(match t.as_str() {
            "inherit" => Auth::Inherit,
            "none" => Auth::None,
            "bearer" => Auth::Bearer { token: o.s("token") },
            "basic" => Auth::Basic { username: o.s("username"), password: o.s("password") },
            "apikey" => Auth::ApiKey { key: o.s("key"), value: o.s("value"), location: o.opt("in")? },
            "oauth2" => Auth::OAuth2 {
                grant: o.s("grant"),
                token_url: o.s("token_url"),
                client_id: o.s("client_id"),
                client_secret: o.s("client_secret"),
                scope: o.s("scope"),
                username: o.s("username"),
                password: o.s("password"),
                client_auth: o.s("client_auth"),
                header_prefix: o.s("header_prefix"),
                access_token: o.s("access_token"),
            },
            "digest" => Auth::Digest { username: o.s("username"), password: o.s("password") },
            "awsv4" => Auth::AwsV4 { access_key: o.s("access_key"), secret_key: o.s("secret_key"), session_token: o.s("session_token"), region: o.s("region"), service: o.s("service") },
            "other" => Auth::Other { kind: o.s("kind"), raw: o.opt("raw")? },
            _ => return Err(unknown(&t, "auth type")),
        })
    }
}

impl<'de> Deserialize<'de> for Body {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let (t, mut o) = Obj::read(d, "mode")?;
        Ok(match t.as_str() {
            "none" => Body::None,
            "raw" => Body::Raw { text: o.s("text"), lang: o.s("lang") },
            "urlencoded" => Body::UrlEncoded { fields: o.opt("fields")? },
            "formdata" => Body::FormData { fields: o.opt("fields")? },
            "graphql" => Body::GraphQl { query: o.s("query"), variables: o.s("variables") },
            "binary" => Body::Binary { file_name: o.s("file_name"), data: o.s("data") },
            _ => return Err(unknown(&t, "body mode")),
        })
    }
}

impl<'de> Deserialize<'de> for ItemData {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let (t, o) = Obj::read(d, "kind")?;
        Ok(match t.as_str() {
            "folder" => ItemData::Folder(o.all()?),
            "request" => ItemData::Request(o.all()?),
            _ => return Err(unknown(&t, "item kind")),
        })
    }
}

impl<'de> Deserialize<'de> for Event {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let (t, mut o) = Obj::read(d, "type")?;
        let w = o.s("workspace_id");
        Ok(match t.as_str() {
            "collection_upserted" => Event::CollectionUpserted { workspace_id: w, collection: o.need("collection")? },
            "collection_deleted" => Event::CollectionDeleted { workspace_id: w, id: o.s("id") },
            "item_upserted" => Event::ItemUpserted { workspace_id: w, item: o.need("item")? },
            "items_deleted" => Event::ItemsDeleted { workspace_id: w, ids: o.opt("ids")? },
            "items_upserted" => Event::ItemsUpserted { workspace_id: w, items: o.opt("items")? },
            "environment_upserted" => Event::EnvironmentUpserted { workspace_id: w, environment: o.need("environment")? },
            "environment_deleted" => Event::EnvironmentDeleted { workspace_id: w, id: o.s("id") },
            "collection_imported" => Event::CollectionImported { workspace_id: w, collection: o.need("collection")?, items: o.opt("items")? },
            "teams_changed" => Event::TeamsChanged { user_ids: o.opt("user_ids")? },
            "notice_posted" => Event::NoticePosted { workspace_id: w, notice: o.need("notice")? },
            "notice_deleted" => Event::NoticeDeleted { workspace_id: w, id: o.need("id")? },
            "server_settings" => Event::ServerSettings { notices: o.opt("notices")? },
            "reset_requests" => Event::ResetRequests { pending: o.opt("pending")? },
            "restored" => Event::Restored { workspace_id: w, ids: o.opt("ids")? },
            "comments_changed" => Event::CommentsChanged { workspace_id: w, doc_id: o.s("doc_id"), count: o.opt("count")? },
            #[cfg(feature = "chat")]
            "chat" => Event::Chat { workspace_id: w, team_id: o.s("team_id"), to: o.opt("to")?, channel_id: o.s("channel_id"), channel: o.opt("channel")?, message: o.opt("message")?, deleted: o.opt("deleted")?, read_by: o.s("read_by"), read_to: o.opt("read_to")?, pinned: o.opt("pinned")? },
            // Without chat (the web app has none): known, but its content is not read, so the
            // chat types' decoders stay out of that build.
            #[cfg(not(feature = "chat"))]
            "chat" => Event::Chat { workspace_id: w, team_id: String::new(), to: vec![], channel_id: String::new(), channel: None, message: None, deleted: 0, read_by: String::new(), read_to: 0, pinned: 0 },
            "collection_roles_changed" => Event::CollectionRolesChanged { workspace_id: w, user_id: o.s("user_id") },
            _ => return Err(unknown(&t, "event")),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// Every variant reads back what the derived writer wrote.
    fn round<T: serde::Serialize + DeserializeOwned + PartialEq + std::fmt::Debug>(x: T) {
        let text = serde_json::to_string(&x).unwrap();
        assert_eq!(from_json::<T>(&text).unwrap(), x, "{text}");
        assert_eq!(serde_json::from_str::<T>(&text).unwrap(), x, "{text}");
    }

    #[test]
    fn auth_round_trip() {
        round(Auth::Inherit);
        round(Auth::None);
        round(Auth::Bearer { token: "t".into() });
        round(Auth::Basic { username: "u".into(), password: "p".into() });
        round(Auth::ApiKey { key: "k".into(), value: "v".into(), location: ApiKeyIn::Query });
        round(Auth::OAuth2 { grant: "password".into(), token_url: "u".into(), client_id: "c".into(), client_secret: "s".into(), scope: "x".into(), username: "a".into(), password: "b".into(), client_auth: "body".into(), header_prefix: "Token".into(), access_token: "at".into() });
        round(Auth::Digest { username: "u".into(), password: "p".into() });
        round(Auth::AwsV4 { access_key: "a".into(), secret_key: "b".into(), session_token: "c".into(), region: "r".into(), service: "s".into() });
        round(Auth::Other { kind: "hawk".into(), raw: json!({"id": 1}) });
        assert!(from_json::<Auth>(r#"{"type":"nope"}"#).is_err());
        assert!(from_json::<Auth>(r#"{"token":"x"}"#).is_err());
    }

    #[test]
    fn body_and_items_round_trip() {
        round(Body::None);
        round(Body::Raw { text: "{}".into(), lang: "json".into() });
        round(Body::UrlEncoded { fields: vec![KV::new("a", "1")] });
        round(Body::FormData { fields: vec![FormField { key: "f".into(), value: "x.png".into(), enabled: true, kind: "file".into(), data: "AA==".into() }] });
        round(Body::GraphQl { query: "{ a }".into(), variables: "{}".into() });
        round(Body::Binary { file_name: "a.bin".into(), data: "AA==".into() });
        let req = RequestData { method: "POST".into(), url: "http://x".into(), auth: Auth::Bearer { token: "{{t}}".into() }, body: Body::Raw { text: "1".into(), lang: "json".into() }, ..Default::default() };
        round(ItemData::Request(req.clone()));
        round(ItemData::Folder(FolderData::default()));
        round(Event::ItemsDeleted { workspace_id: "w".into(), ids: vec!["a".into()] });
        round(Event::ServerSettings { notices: true });
        round(Event::NoticeDeleted { workspace_id: "w".into(), id: 7 });
        round(Event::CommentsChanged { workspace_id: "w".into(), doc_id: "d".into(), count: 3 });
        #[cfg(feature = "chat")]
        chat_events();
        #[cfg(not(feature = "chat"))]
        assert!(matches!(from_json::<Event>(r#"{"type":"chat","workspace_id":"w","channel_id":"c","deleted":0}"#), Ok(Event::Chat { channel: None, .. })));
        let mut locked = req.clone();
        locked.settings.private.auth = true;
        round(ItemData::Request(locked));
        assert!(from_json::<Event>(r#"{"type":"item_upserted","workspace_id":"w"}"#).is_err());
    }

    #[cfg(feature = "chat")]
    fn chat_events() {
        let msg = ChatMessage { id: 4, channel_id: "c".into(), user_id: "u".into(), user_name: "Ann".into(), body: "hi @Bo".into(), card: Some(ChatCard { kind: "request".into(), id: "r".into(), name: "Login".into(), method: "POST".into(), ..Default::default() }), mentions: vec!["b".into()], at: 9, edited_at: 0 };
        round(Event::Chat { workspace_id: "w".into(), team_id: String::new(), to: vec!["u".into(), "b".into()], channel_id: "c".into(), channel: None, message: Some(msg), deleted: 0, read_by: String::new(), read_to: 0, pinned: 0 });
        round(Event::Chat { workspace_id: "w".into(), team_id: "t".into(), to: vec![], channel_id: "c".into(), channel: Some(ChatChannel { id: "c".into(), name: "general".into(), team_id: "t".into(), peer_read: 3, last_body: "hi".into(), ..Default::default() }), message: None, deleted: 0, read_by: String::new(), read_to: 0, pinned: 0 });
        round(Event::Chat { workspace_id: "w".into(), team_id: String::new(), to: vec!["a".into(), "b".into()], channel_id: "c".into(), channel: None, message: None, deleted: 0, read_by: "b".into(), read_to: 7, pinned: 0 });
        round(Event::Chat { workspace_id: "w".into(), team_id: "t".into(), to: vec![], channel_id: "c".into(), channel: None, message: None, deleted: 0, read_by: String::new(), read_to: 0, pinned: -9 });
    }
}
