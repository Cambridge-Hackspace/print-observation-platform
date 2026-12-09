//! A client for BAM!'s REST API (#20), as of BAM! v0.20.0, and its stock (#76)
//! as of v0.20.1.
//!
//! POP reads printers from a BAM! category, never writes them, and never
//! keeps an inventory of its own (ADR 0001). It holds an API token whose role
//! has `assets.read` and `events.read`, ideally narrowed with a BAM! scope to
//! the printer category (docs/integrations/bam.md). The one thing it may add
//! is a spool of filament (#259), with `assets.write` in the filament's
//! scope only.
//!
//! What BAM! does that the client works with, all checked against its source
//! and recorded from a real one (tests/recordings):
//!
//! - `GET /api/v1/assets?category_id=` is not paged, and does not include
//!   subcategories; archived assets are left out unless `archived=true`,
//!   which gives only them.
//! - Field values are strings, keyed by the field's key.
//! - An asset the token may not read is a 404, and is left out of lists.
//! - An asset counted by quantity has `stock`, `null` otherwise. A spool of
//!   filament is one, in grams (#76).
//! - An empty list can come as `null` rather than `[]`: the asset list does,
//!   for a category with nothing in it and for one with nothing archived
//!   (BAM!'s internal/api/assets.go). Every list and map POP reads takes
//!   `null` as empty, so a new, empty printer category is not an error.

use std::{collections::HashMap, time::Duration};

use reqwest::{StatusCode, header};
use serde::{Deserialize, Deserializer, de::DeserializeOwned};
use serde_json::Value;

/// `null` as the empty value, for a list or map BAM! may send as `null`.
fn null_is_empty<'de, D, T>(d: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Default + Deserialize<'de>,
{
    Ok(Option::<T>::deserialize(d)?.unwrap_or_default())
}

/// A category, flat: the tree is its `parent_id`s.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Category {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub parent_id: Option<String>,
}

/// A field's definition.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Field {
    pub id: String,
    pub key: String,
    pub label: String,
    /// text, number, date, url, select or person.
    pub validation_type: String,
    #[serde(default)]
    pub options: Option<Value>,
}

/// A field as a category has it, inherited or its own.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct EffectiveField {
    pub field: Field,
    pub is_required: bool,
}

impl Field {
    /// The values a select field allows.
    pub fn choices(&self) -> Vec<String> {
        self.options
            .as_ref()
            .and_then(|o| o.get("choices"))
            .and_then(Value::as_array)
            .map(|cs| {
                cs.iter()
                    .filter_map(|c| c.get("value").and_then(Value::as_str).map(str::to_owned))
                    .collect()
            })
            .unwrap_or_default()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct AssetCore {
    pub id: String,
    pub name: String,
    pub updated_at: String,
    /// When it was archived; absent when it is not.
    #[serde(default)]
    pub archived_at: Option<String>,
    /// Its stock, when BAM! counts it by quantity: a spool's grams (#76).
    #[serde(default)]
    pub stock: Option<Stock>,
}

/// An asset's stock, counted by quantity (BAM!'s docs/stock-and-lending.md).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Stock {
    /// A whole number, 0 or more: grams, for a spool.
    pub quantity: i64,
    /// Its unit, "g" for a spool; may be empty.
    #[serde(default)]
    pub unit: String,
    /// Below this it runs low; absent for no threshold.
    #[serde(default)]
    pub low_stock_threshold: Option<i64>,
    /// Whether BAM! says it is running low. BAM! holds the flag off while a
    /// pool the asset counts in still holds enough (its "quiet bins"), so
    /// this is BAM!'s word, not quantity below threshold.
    #[serde(default)]
    pub is_running_low: bool,
}

/// An asset, as much of it as POP reads.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Asset {
    pub asset: AssetCore,
    #[serde(default, deserialize_with = "null_is_empty")]
    pub categories: Vec<Category>,
    /// Every value a string, by the field's key.
    #[serde(default, deserialize_with = "null_is_empty")]
    pub field_values: HashMap<String, String>,
    #[serde(default, deserialize_with = "null_is_empty")]
    pub effective_fields: Vec<EffectiveField>,
}

/// Something that happened in BAM!.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Event {
    pub id: String,
    /// asset.created, asset.edited, asset.archived, asset.restored, ...
    pub kind: String,
    #[serde(default)]
    pub category_id: Option<String>,
    #[serde(default)]
    pub asset_id: Option<String>,
    pub created_at: String,
}

/// Why a request to BAM! failed, in words that say what to do about it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BamError {
    /// The token is wrong, expired or revoked: an admin gives POP a new one.
    Token(String),
    /// The token's role lacks a permission POP needs.
    Permission(String),
    /// No such thing, or one the token may not see.
    NotFound,
    /// BAM! could not be reached at all.
    Unreachable(String),
    /// BAM! answered, but not with what POP expected.
    Unexpected(String),
    /// A use of more than an asset has (#78): BAM! changed nothing.
    NotEnough(String),
}

impl BamError {
    /// How much is left, when BAM! refused a use for want of it: its words
    /// are "not enough stock: 680 left".
    pub fn left(&self) -> Option<i64> {
        let Self::NotEnough(m) = self else {
            return None;
        };
        m.rsplit_once(": ")?
            .1
            .strip_suffix(" left")?
            .trim()
            .parse()
            .ok()
    }
}

impl std::fmt::Display for BamError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Token(m) => write!(
                f,
                "BAM! refused POP's token ({m}); an admin needs to give POP a new one"
            ),
            Self::Permission(m) => write!(
                f,
                "BAM! says POP's token may not do this ({m}); its role needs assets.read and events.read, stock.record to use filament, and assets.write in the filament's scope to add spools"
            ),
            Self::NotFound => write!(f, "BAM! has no such thing, or POP's token may not see it"),
            Self::Unreachable(m) => write!(f, "BAM! cannot be reached: {m}"),
            Self::Unexpected(m) => write!(f, "BAM! answered unexpectedly: {m}"),
            Self::NotEnough(m) => write!(f, "BAM! says there isn't enough: {m}"),
        }
    }
}

impl std::error::Error for BamError {}

/// BAM!'s error envelope: `{"error": "..."}`.
#[derive(Deserialize)]
struct ErrorBody {
    error: String,
}

#[derive(Deserialize)]
struct Assets {
    #[serde(deserialize_with = "null_is_empty")]
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct One {
    asset: Asset,
}

#[derive(Deserialize)]
struct Categories {
    #[serde(deserialize_with = "null_is_empty")]
    categories: Vec<Category>,
}

#[derive(Deserialize)]
struct Fields {
    #[serde(deserialize_with = "null_is_empty")]
    fields: Vec<EffectiveField>,
}

#[derive(Deserialize)]
struct Events {
    #[serde(deserialize_with = "null_is_empty")]
    events: Vec<Event>,
    more: bool,
}

/// A new asset, as `POST /api/v1/assets` takes one (#259): its name, the
/// categories it goes in, its fields by key, and its stock when it is
/// counted by quantity. BAM! files it as confirmed unless its categories use
/// review states, where it starts as a draft (BAM!'s docs/review.md).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct NewAsset {
    pub name: String,
    pub category_ids: Vec<String>,
    pub field_values: std::collections::BTreeMap<String, String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stock: Option<NewStock>,
}

/// A new asset's stock: how many, of what, with no threshold of its own.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct NewStock {
    pub quantity: i64,
    pub unit: String,
    pub low_stock_threshold: Option<i64>,
}

/// A client for one BAM!.
#[derive(Clone)]
pub struct Bam {
    base: String,
    token: String,
    http: reqwest::Client,
}

impl Bam {
    /// `base` is BAM!'s address, `https://bam.example.org`.
    pub fn new(base: impl Into<String>, token: impl Into<String>) -> Result<Self, BamError> {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(20))
            .user_agent(concat!("POP/", env!("CARGO_PKG_VERSION")))
            .build()
            .map_err(|e| BamError::Unexpected(format!("cannot make an HTTP client: {e}")))?;
        Ok(Self {
            base: base.into().trim_end_matches('/').to_owned(),
            token: token.into(),
            http,
        })
    }

    pub(crate) fn base(&self) -> &str {
        &self.base
    }

    pub(crate) fn token(&self) -> &str {
        &self.token
    }

    async fn get<T: DeserializeOwned>(&self, path: &str) -> Result<T, BamError> {
        self.request(reqwest::Method::GET, path, None).await
    }

    async fn request<T: DeserializeOwned>(
        &self,
        method: reqwest::Method,
        path: &str,
        body: Option<Value>,
    ) -> Result<T, BamError> {
        let mut req = self.http.request(method, format!("{}{path}", self.base));
        if let Some(b) = body {
            req = req.json(&b);
        }
        let res = req
            .header(header::AUTHORIZATION, format!("Bearer {}", self.token))
            .header(header::ACCEPT, "application/json")
            .send()
            .await
            .map_err(|e| BamError::Unreachable(format!("{}: {e}", self.base)))?;
        let status = res.status();
        let body = res
            .bytes()
            .await
            .map_err(|e| BamError::Unreachable(format!("the answer was cut off: {e}")))?;
        let said = || {
            serde_json::from_slice::<ErrorBody>(&body)
                .map(|e| e.error)
                .unwrap_or_else(|_| format!("HTTP {status}"))
        };
        match status {
            s if s.is_success() => serde_json::from_slice(&body).map_err(|e| {
                BamError::Unexpected(format!("{path}: not the JSON POP expects: {e}"))
            }),
            StatusCode::UNAUTHORIZED => Err(BamError::Token(said())),
            StatusCode::FORBIDDEN => Err(BamError::Permission(said())),
            StatusCode::NOT_FOUND => Err(BamError::NotFound),
            StatusCode::CONFLICT if said().starts_with("not enough") => {
                Err(BamError::NotEnough(said()))
            }
            _ => Err(BamError::Unexpected(format!("{path}: {}", said()))),
        }
    }

    /// Every category, flat.
    pub async fn categories(&self) -> Result<Vec<Category>, BamError> {
        Ok(self
            .get::<Categories>("/api/v1/categories")
            .await?
            .categories)
    }

    /// The fields a category's assets have, its own and inherited.
    pub async fn fields(&self, category: &str) -> Result<Vec<EffectiveField>, BamError> {
        Ok(self
            .get::<Fields>(&format!("/api/v1/categories/{}/fields", enc(category)))
            .await?
            .fields)
    }

    /// The assets directly in `category` (not its subcategories): those in
    /// use, or (`archived`) only those archived.
    pub async fn assets(&self, category: &str, archived: bool) -> Result<Vec<Asset>, BamError> {
        let q = if archived { "archived=true&" } else { "" };
        Ok(self
            .get::<Assets>(&format!("/api/v1/assets?{q}category_id={}", enc(category)))
            .await?
            .assets)
    }

    pub async fn asset(&self, id: &str) -> Result<Asset, BamError> {
        Ok(self
            .get::<One>(&format!("/api/v1/assets/{}", enc(id)))
            .await?
            .asset)
    }

    /// Events of `kinds` in `category` and its subcategories, oldest first,
    /// after `after` (or the last hour), and whether there are more.
    pub async fn events(
        &self,
        after: Option<&str>,
        kinds: &[&str],
        category: &str,
    ) -> Result<(Vec<Event>, bool), BamError> {
        let mut path = format!(
            "/api/v1/events?kinds={}&categories={}&limit=500",
            kinds.join(","),
            enc(category)
        );
        if let Some(a) = after {
            path.push_str(&format!("&after={}", enc(a)));
        }
        let e: Events = self.get(&path).await?;
        Ok((e.events, e.more))
    }

    /// Use `amount` of an asset counted by quantity, as a print does of a
    /// spool's grams (#78): BAM! takes it under its inventory lock, or, when
    /// there isn't that much, changes nothing and says how much is left
    /// ([`BamError::NotEnough`]). The asset as it is after.
    pub async fn use_up(&self, id: &str, amount: i64) -> Result<Asset, BamError> {
        self.quantity(id, serde_json::json!({ "adjust": -amount }))
            .await
    }

    /// Give back `amount`, as when a print taken from a spool never started.
    pub async fn give_back(&self, id: &str, amount: i64) -> Result<Asset, BamError> {
        self.quantity(id, serde_json::json!({ "adjust": amount }))
            .await
    }

    /// Set an asset's quantity, as weighing a spool does (#79).
    pub async fn set_quantity(&self, id: &str, quantity: i64) -> Result<Asset, BamError> {
        self.quantity(id, serde_json::json!({ "set": quantity }))
            .await
    }

    async fn quantity(&self, id: &str, body: Value) -> Result<Asset, BamError> {
        Ok(self
            .request::<One>(
                reqwest::Method::POST,
                &format!("/api/v1/assets/{}/quantity", enc(id)),
                Some(body),
            )
            .await?
            .asset)
    }

    /// Add an asset (#259), as a spool of filament is added: the asset as
    /// BAM! made it. BAM! wants `assets.write` in the scopes of every
    /// category it goes in ([`BamError::Permission`] otherwise, its words
    /// naming the scope), and refuses one without a required field, saying
    /// which ([`BamError::Unexpected`], with BAM!'s words).
    pub async fn add(&self, asset: &NewAsset) -> Result<Asset, BamError> {
        let body = serde_json::to_value(asset)
            .map_err(|e| BamError::Unexpected(format!("cannot write the asset: {e}")))?;
        Ok(self
            .request::<One>(reqwest::Method::POST, "/api/v1/assets", Some(body))
            .await?
            .asset)
    }

    /// Whether BAM! answers, takes the token, and has the printer category.
    pub async fn check(&self, category: &str) -> Result<(), BamError> {
        let all = self.categories().await?;
        if all.iter().any(|c| c.id == category) {
            Ok(())
        } else {
            Err(BamError::Unexpected(format!(
                "there is no category {category}, or POP's token may not see it"
            )))
        }
    }
}

/// An id or name, made safe for a URL path or query.
pub(crate) fn enc(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                (b as char).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}
