//! A fake BAM! (#20, #22) built from a real one's recorded answers
//! (tests/recordings, made by tools/bam/record.py), over real HTTP and a real
//! WebSocket on a real port.
//!
//! The assets of every category the recording lists are state, seeded from
//! it: a test can edit, archive, restore or add one, or change a spool's
//! weight, and the fake answers those categories' reads from that state, by
//! the categories each asset is in, and tells live subscribers, with frames
//! made from the recorded ones. Every other request is answered as recorded,
//! matched by method, path and query (in any order); one the recording lacks
//! is a 404 naming it. The token is checked as BAM! checks it, with BAM!'s
//! own refusals.
//!
//! Faults: a body that is not JSON, the live connections dropped, new ones
//! refused (BAM! unreachable, for the live side), and a change made without
//! its event (the backstop's case).

use std::{
    collections::{BTreeMap, BTreeSet},
    net::SocketAddr,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU32, AtomicU64, Ordering},
    },
};

use axum::{
    Router,
    body::Body,
    extract::{
        Request, State,
        ws::{Message, WebSocket, WebSocketUpgrade, rejection::WebSocketUpgradeRejection},
    },
    http::{StatusCode, header},
    response::{IntoResponse, Response},
    routing::get,
};
use serde_json::{Value, json};
use tokio::{net::TcpListener, sync::broadcast, task::JoinHandle};

/// The token the fake accepts.
pub const TOKEN: &str = "bam_fake_token_for_tests";

#[derive(Clone)]
struct Answer {
    status: u16,
    body: Value,
}

/// What the fake needs to add assets as BAM! does (#259), from
/// tests/recordings/v0.20.1/add_spool.json.
#[derive(Clone)]
struct Adding {
    /// The asset BAM! made, to make new ones from.
    made: Value,
    /// The categories the token may put assets in: its `assets.write` scope.
    in_scope: BTreeSet<String>,
    /// The fields a new asset may not be without, by key.
    required: Vec<String>,
    /// BAM!'s refusal of a category outside the token's scope.
    outside_scope: Answer,
    /// BAM!'s refusal of one without a required field, with the field's
    /// label and key where the recording has "Material" and material.
    without_field: String,
}

#[derive(Clone)]
enum Push {
    Frame(Value),
    Drop,
}

struct Shared {
    answers: BTreeMap<String, Answer>,
    unauthorized: Answer,
    anonymous: Answer,
    /// The categories whose reads are answered from state.
    listed: BTreeSet<String>,
    /// Their assets, in use and archived, by id.
    assets: Mutex<BTreeMap<String, Value>>,
    /// Recorded frames, by event kind, to make new ones from; and hello.
    templates: BTreeMap<String, Value>,
    hello: Value,
    garbage: Mutex<Option<String>>,
    /// Whether POP's token may change stock (#78): BAM!'s refusal, as
    /// recorded, while it may not.
    forbid_stock: Mutex<bool>,
    forbidden: Answer,
    /// Whether, and how, POP's token may add an asset (#259): none, as
    /// BAM! refuses a token without `assets.write`.
    adding: Mutex<Option<Adding>>,
    refuse_live: Mutex<bool>,
    requests: Mutex<Vec<String>>,
    category_reads: AtomicU32,
    live_opened: AtomicU32,
    seq: AtomicU64,
    pushes: broadcast::Sender<Push>,
}

/// A fake BAM!, listening until dropped.
pub struct FakeBam {
    addr: SocketAddr,
    shared: Arc<Shared>,
    task: JoinHandle<()>,
    /// The recording's ids, by the name the recorder gave them.
    pub ids: BTreeMap<String, String>,
}

impl Drop for FakeBam {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// "GET /api/v1/assets?b=2&a=1" as "GET /api/v1/assets?a=1&b=2".
fn key(method: &str, path_and_query: &str) -> String {
    let (path, query) = path_and_query
        .split_once('?')
        .unwrap_or((path_and_query, ""));
    let mut q: Vec<&str> = query.split('&').filter(|p| !p.is_empty()).collect();
    q.sort_unstable();
    if q.is_empty() {
        format!("{method} {path}")
    } else {
        format!("{method} {path}?{}", q.join("&"))
    }
}

fn now() -> String {
    // A fixed, well-formed time: what matters to POP is that it changes.
    let n = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!("2026-11-16T12:00:00.{:09}Z", n % 1_000_000_000)
}

impl FakeBam {
    /// Serve a recording: the JSON tools/bam/record.py wrote.
    pub async fn start(recording: &str) -> Self {
        Self::start_all(&[("", recording)]).await
    }

    /// Serve several recordings as one BAM!, as a space's BAM! holds both
    /// its printers and its filament: each `(prefix, recording)`'s ids are
    /// named with its prefix (`"filament."` makes `filament.coral`), and the
    /// category lists are joined. The first gives the refusals and hello.
    /// Any other request two recordings both answer is refused, as it would
    /// be ambiguous.
    pub async fn start_all(recordings: &[(&str, &str)]) -> Self {
        let mut ids = BTreeMap::new();
        let mut answers: BTreeMap<String, Answer> = BTreeMap::new();
        let mut refusals = None;
        let mut hello = None;
        let mut assets = BTreeMap::new();
        let mut listed = BTreeSet::new();
        let mut templates = BTreeMap::new();
        for (prefix, recording) in recordings {
            let rec: Value = serde_json::from_str(recording).expect("a recording");
            for (k, v) in rec["ids"].as_object().expect("ids") {
                let name = format!("{prefix}{k}");
                let id = v.as_str().unwrap().to_owned();
                assert!(
                    ids.insert(name.clone(), id).is_none(),
                    "two recordings name {name}"
                );
            }
            let recorded = rec["recorded"].as_object().expect("recorded answers");
            for (name, r) in recorded {
                // Not answers by request: the WebSocket's frames are templates
                // (the plain request is BAM!'s 426, recorded on its own), and the
                // two refusals are served by the token check, whatever is asked.
                // Nor is an answer to another token's request: the fake has one.
                if ["live", "bad_token", "no_token", "use_without_permission"]
                    .contains(&name.as_str())
                {
                    continue;
                }
                let k = key(r["method"].as_str().unwrap(), r["path"].as_str().unwrap());
                // A request with a body is told apart by it: a use and a weigh
                // go to the same path.
                let k = match r.get("request") {
                    Some(body) => with_body(&k, body),
                    None => k,
                };
                let a = Answer {
                    status: r["status"].as_u64().expect("a status") as u16,
                    body: r["body"].clone(),
                };
                match answers.get_mut(&k) {
                    None => {
                        answers.insert(k, a);
                    }
                    // One BAM! has one list of categories: both recordings'.
                    Some(was) if k == "GET /api/v1/categories" => {
                        let more = a.body["categories"].as_array().cloned().unwrap_or_default();
                        was.body["categories"]
                            .as_array_mut()
                            .expect("a list of categories")
                            .extend(more);
                    }
                    Some(_) => panic!("the recordings answer {k} twice"),
                }
            }
            let named = |n: &str| {
                let r = &recorded[n];
                Answer {
                    status: r["status"].as_u64().unwrap() as u16,
                    body: r["body"].clone(),
                }
            };
            refusals.get_or_insert_with(|| (named("bad_token"), named("no_token")));
            // Every category the recording lists, its assets in use and
            // archived as state. (The two refusals ask for a list too, but are
            // not answers by request.)
            for (name, r) in recorded {
                if ["bad_token", "no_token"].contains(&name.as_str()) || r["method"] != "GET" {
                    continue;
                }
                let k = key("GET", r["path"].as_str().unwrap());
                let Some(category) = listing_of(&k) else {
                    continue;
                };
                listed.insert(category.1);
                // `null` for none, as BAM! sends it.
                for a in r["body"]["assets"].as_array().into_iter().flatten() {
                    assets.insert(a["asset"]["id"].as_str().unwrap().to_owned(), a.clone());
                }
            }
            // Frames to make new ones from: the live ones recorded, and the event
            // history's, wrapped as BAM! wraps them (internal/api/live.go).
            let frames = recorded["live"]["body"]["frames"]
                .as_array()
                .expect("live frames")
                .clone();
            hello.get_or_insert_with(|| frames[0].clone());
            for e in recorded["events"]["body"]["events"]
                .as_array()
                .expect("events")
            {
                templates.insert(
                    e["kind"].as_str().unwrap().to_owned(),
                    json!({"type": "event", "event": e}),
                );
            }
            for f in &frames[1..] {
                templates.insert(f["event"]["kind"].as_str().unwrap().to_owned(), f.clone());
            }
        }
        let (unauthorized, anonymous) = refusals.expect("at least one recording");
        let forbidden = recordings
            .iter()
            .find_map(|(_, r)| {
                let rec: Value = serde_json::from_str(r).ok()?;
                let a = &rec["recorded"]["use_without_permission"];
                a.is_object().then(|| Answer {
                    status: a["status"].as_u64().unwrap() as u16,
                    body: a["body"].clone(),
                })
            })
            .unwrap_or(Answer {
                status: 403,
                body: json!({ "error": "Forbidden: insufficient permissions" }),
            });
        let hello = hello.expect("at least one recording");
        let shared = Arc::new(Shared {
            answers,
            unauthorized,
            anonymous,
            listed,
            assets: Mutex::new(assets),
            templates,
            hello,
            garbage: Mutex::new(None),
            forbid_stock: Mutex::new(false),
            forbidden,
            adding: Mutex::new(None),
            refuse_live: Mutex::new(false),
            requests: Mutex::new(Vec::new()),
            category_reads: AtomicU32::new(0),
            live_opened: AtomicU32::new(0),
            seq: AtomicU64::new(1),
            pushes: broadcast::channel(256).0,
        });
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("a free port");
        let addr = listener.local_addr().expect("its address");
        let app = Router::new()
            .route("/api/v1/events/live", get(live))
            .fallback(answer)
            .with_state(shared.clone());
        let task = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        Self {
            addr,
            shared,
            task,
            ids,
        }
    }

    pub fn url(&self) -> String {
        format!("http://{}", self.addr)
    }

    /// An id from the recording, by the recorder's name for it.
    pub fn id(&self, name: &str) -> &str {
        &self.ids[name]
    }

    /// Refuse every stock change from now on, as BAM! does a token whose
    /// role lacks `stock.record`, or allow them again.
    pub fn forbid_stock(&self, forbid: bool) {
        *self.shared.forbid_stock.lock().unwrap() = forbid;
    }

    /// Let POP's token add assets (#259), as a role with `assets.write` in
    /// a scope does: into `in_scope` (category ids) only, refusing any
    /// other category and any asset without one of `required` (field keys),
    /// in BAM!'s words from `recording` (tools/bam/record_add_spool.py).
    /// Until this, every add is refused as BAM! refuses a token without
    /// `assets.write`.
    pub fn let_add(&self, recording: &str, in_scope: &[&str], required: &[&str]) {
        let rec: Value = serde_json::from_str(recording).expect("a recording");
        let r = &rec["recorded"];
        let answer = |n: &str| Answer {
            status: r[n]["status"].as_u64().expect("a status") as u16,
            body: r[n]["body"].clone(),
        };
        let without_field = r["add_without_material"]["body"]["error"]
            .as_str()
            .expect("BAM!'s words")
            .replace("\"Material\"", "\"{label}\"")
            .replace("(material)", "({key})");
        assert!(
            without_field.contains("{label}") && without_field.contains("{key}"),
            "the recording names the material: {without_field}"
        );
        *self.shared.adding.lock().unwrap() = Some(Adding {
            made: r["add"]["body"]["asset"].clone(),
            in_scope: in_scope.iter().map(|c| (*c).to_owned()).collect(),
            required: required.iter().map(|k| (*k).to_owned()).collect(),
            outside_scope: answer("add_outside_scope"),
            without_field,
        });
    }

    /// A spool's weight, as the fake has it now.
    pub fn stock(&self, id: &str) -> Option<i64> {
        self.shared.assets.lock().unwrap().get(id)?["asset"]["stock"]["quantity"].as_i64()
    }

    /// Answer every request from now on with a body that is not JSON.
    pub fn send_garbage(&self, on: bool) {
        *self.shared.garbage.lock().unwrap() =
            on.then(|| "<html>a proxy's error page</html>".into());
    }

    /// Answer every request from now on with `body`, as JSON.
    pub fn send_body(&self, body: &str) {
        *self.shared.garbage.lock().unwrap() = Some(body.into());
    }

    /// Every request it has answered, as "METHOD path?query".
    pub fn requests(&self) -> Vec<String> {
        self.shared.requests.lock().unwrap().clone()
    }

    /// How many times a listed category's assets have been read.
    pub fn category_reads(&self) -> u32 {
        self.shared.category_reads.load(Ordering::SeqCst)
    }

    /// How many live connections it has accepted.
    pub fn live_opened(&self) -> u32 {
        self.shared.live_opened.load(Ordering::SeqCst)
    }

    /// Drop every live connection.
    pub fn drop_live(&self) {
        let _ = self.shared.pushes.send(Push::Drop);
    }

    /// Refuse new live connections, as a BAM! that cannot be reached does.
    pub fn refuse_live(&self, refuse: bool) {
        *self.shared.refuse_live.lock().unwrap() = refuse;
    }

    fn change(&self, id: &str, kind: &str, notify: bool, f: impl FnOnce(&mut Value)) {
        let name = {
            let mut assets = self.shared.assets.lock().unwrap();
            let a = assets
                .get_mut(id)
                .unwrap_or_else(|| panic!("no asset {id} in the category"));
            f(a);
            a["asset"]["updated_at"] = json!(now());
            a["asset"]["name"].clone()
        };
        if notify {
            self.notify(kind, id, name);
        }
    }

    fn notify(&self, kind: &str, id: &str, name: Value) {
        self.notify_with(kind, id, name, |_| {});
    }

    fn notify_with(&self, kind: &str, id: &str, name: Value, payload: impl FnOnce(&mut Value)) {
        notify_frame(&self.shared, kind, id, name, payload);
    }

    /// Set one of a printer's fields, as an admin editing it in BAM! does.
    pub fn edit(&self, id: &str, field: &str, value: &str) {
        self.change(id, "asset.edited", true, |a| {
            a["field_values"][field] = json!(value);
        });
    }

    /// Set a field with no event sent: a change a live connection missed.
    pub fn edit_without_event(&self, id: &str, field: &str, value: &str) {
        self.change(id, "asset.edited", false, |a| {
            a["field_values"][field] = json!(value);
        });
    }

    /// Move an asset to other categories, by id, as an admin recategorizing
    /// it in BAM! does.
    pub fn recategorize(&self, id: &str, categories: &[&str]) {
        let cats: Vec<Value> = categories
            .iter()
            .map(|c| json!({ "id": c, "name": format!("Category {c}") }))
            .collect();
        self.change(id, "asset.edited", true, |a| {
            a["categories"] = json!(cats);
        });
    }

    pub fn archive(&self, id: &str) {
        let at = now();
        self.change(id, "asset.archived", true, |a| {
            a["asset"]["archived_at"] = json!(at)
        });
    }

    pub fn restore(&self, id: &str) {
        self.change(id, "asset.restored", true, |a| {
            if let Some(o) = a["asset"].as_object_mut() {
                o.remove("archived_at");
            }
        });
    }

    /// Set a spool's weight, as a use or a restock in BAM! does: its
    /// quantity changes, with BAM!'s event for it. Its running-low flag is
    /// left as it is, since BAM! sets that by thresholds and pools the fake
    /// does not keep: [`FakeBam::flag`] sets it.
    pub fn set_stock(&self, id: &str, quantity: i64) {
        let mut change = 0;
        self.change(id, "asset.quantity_changed", false, |a| {
            let was = a["asset"]["stock"]["quantity"]
                .as_i64()
                .expect("an asset counted by quantity");
            change = quantity - was;
            a["asset"]["stock"]["quantity"] = json!(quantity);
        });
        let name = self.shared.assets.lock().unwrap()[id]["asset"]["name"].clone();
        self.notify_with("asset.quantity_changed", id, name, |p| {
            p["change"] = json!(change);
            p["quantity"] = json!(quantity);
        });
    }

    /// Flag a spool running low, or restocked, with BAM!'s event for it.
    pub fn flag(&self, id: &str, low: bool) {
        let kind = if low {
            "asset.running_low"
        } else {
            "asset.restocked"
        };
        let mut quantity = json!(null);
        self.change(id, kind, false, |a| {
            a["asset"]["stock"]["is_running_low"] = json!(low);
            quantity = a["asset"]["stock"]["quantity"].clone();
        });
        let name = self.shared.assets.lock().unwrap()[id]["asset"]["name"].clone();
        self.notify_with(kind, id, name, |p| p["quantity"] = quantity);
    }

    /// A new printer in the category: a copy of `like`, with its own id, name
    /// and fields. Returns its id.
    pub fn add(&self, like: &str, name: &str, fields: Value) -> String {
        let n = self.shared.seq.fetch_add(1, Ordering::SeqCst);
        let id = format!("00000000-0000-4000-8000-{n:012}");
        let mut a = self.shared.assets.lock().unwrap()[like].clone();
        a["asset"]["id"] = json!(id);
        a["asset"]["name"] = json!(name);
        a["asset"]["created_at"] = json!(now());
        if let Some(o) = a["asset"].as_object_mut() {
            o.remove("archived_at");
        }
        a["field_values"] = fields;
        self.shared.assets.lock().unwrap().insert(id.clone(), a);
        self.notify("asset.created", &id, json!(name));
        id
    }
}

/// A request's key with its JSON body: serde_json orders an object's keys,
/// so the same body is the same key however it was written.
fn with_body(k: &str, body: &Value) -> String {
    format!("{k} {body}")
}

/// A request for a category's assets, as (archived, category id).
fn listing_of(k: &str) -> Option<(bool, String)> {
    let q = k.strip_prefix("GET /api/v1/assets?")?;
    let (archived, rest) = match q.strip_prefix("archived=true&") {
        Some(rest) => (true, rest),
        None => (false, q),
    };
    let category = rest.strip_prefix("category_id=")?;
    (!category.contains('&')).then(|| (archived, category.to_owned()))
}

fn respond(a: &Answer) -> Response {
    json_response(a.status, &a.body)
}

fn json_response(status: u16, body: &Value) -> Response {
    Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(body.to_string()))
        .expect("a response")
}

/// BAM!'s refusal for a request's token, if it has one to give.
fn refused(s: &Shared, req_auth: Option<&str>) -> Option<Response> {
    match req_auth {
        None => Some(respond(&s.anonymous)),
        Some(a) if a != format!("Bearer {TOKEN}") => Some(respond(&s.unauthorized)),
        Some(_) => None,
    }
}

async fn answer(State(s): State<Arc<Shared>>, req: Request) -> Response {
    let pq = req
        .uri()
        .path_and_query()
        .map(|p| p.as_str().to_owned())
        .unwrap_or_default();
    let k = key(req.method().as_str(), &pq);
    s.requests.lock().unwrap().push(k.clone());
    let auth = req
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);
    if let Some(r) = refused(&s, auth.as_deref()) {
        return r;
    }
    if let Some(body) = s.garbage.lock().unwrap().clone() {
        return Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body))
            .expect("a response");
    }
    // A listed category's assets, from state, as BAM! orders them: newest
    // first. Only the category's own: BAM!'s list leaves out subcategories'.
    let listing = |category: &str, archived: bool| {
        s.category_reads.fetch_add(1, Ordering::SeqCst);
        let mut list: Vec<Value> = s
            .assets
            .lock()
            .unwrap()
            .values()
            .filter(|a| a["asset"].get("archived_at").is_some() == archived)
            .filter(|a| {
                a["categories"]
                    .as_array()
                    .is_some_and(|cs| cs.iter().any(|c| c["id"] == category))
            })
            .cloned()
            .collect();
        list.sort_by(|a, b| {
            b["asset"]["created_at"]
                .as_str()
                .cmp(&a["asset"]["created_at"].as_str())
        });
        // Nothing to list is `null`, not `[]`, as BAM! v0.20.0 sends it: its
        // list is a Go slice left nil (internal/api/assets.go). Seen live on
        // a new, empty printer category, which POP took for an error.
        let list = if list.is_empty() {
            Value::Null
        } else {
            Value::from(list)
        };
        json_response(200, &json!({ "assets": list }))
    };
    if let Some((archived, category)) = listing_of(&k)
        && s.listed.contains(&category)
    {
        return listing(&category, archived);
    }
    if let Some(id) = k.strip_prefix("GET /api/v1/assets/")
        && let Some(a) = s.assets.lock().unwrap().get(id)
    {
        return json_response(200, &json!({ "asset": a }));
    }
    // A request with a body is answered by its body, as recorded.
    let k = if req.method() == axum::http::Method::GET {
        k
    } else {
        let bytes = axum::body::to_bytes(req.into_body(), 1 << 20)
            .await
            .unwrap_or_default();
        let body = serde_json::from_slice::<Value>(&bytes).ok();
        // A stock change to an asset the fake keeps is made, as BAM! makes
        // it, rather than answered as recorded.
        if let Some(id) = k
            .strip_prefix("POST /api/v1/assets/")
            .and_then(|r| r.strip_suffix("/quantity"))
            && s.assets.lock().unwrap().contains_key(id)
        {
            return quantity(&s, id, body.unwrap_or(Value::Null));
        }
        // A new asset is made, as BAM! makes it (#259).
        if k == "POST /api/v1/assets" {
            return add(&s, body.unwrap_or(Value::Null));
        }
        match body {
            Some(body) => with_body(&k, &body),
            None => k,
        }
    };
    match s.answers.get(&k) {
        Some(a) => respond(a),
        None => json_response(
            404,
            &json!({ "error": format!("the recording has no answer for {k}") }),
        ),
    }
}

/// Tell every live connection of a `kind` event about asset `id`, made from
/// the recorded frame of that kind.
fn notify_frame(s: &Shared, kind: &str, id: &str, name: Value, payload: impl FnOnce(&mut Value)) {
    let mut frame = s
        .templates
        .get(kind)
        .unwrap_or_else(|| panic!("no recorded {kind} frame"))
        .clone();
    let n = s.seq.fetch_add(1, Ordering::SeqCst);
    let e = &mut frame["event"];
    e["id"] = json!(format!("fake-event-{n}"));
    e["asset_id"] = json!(id);
    e["created_at"] = json!(now());
    e["payload"]["asset"] = json!({ "id": id, "name": name });
    payload(&mut e["payload"]);
    let _ = s.pushes.send(Push::Frame(frame));
}

/// `POST /api/v1/assets` as BAM! v0.20.1's handleCreateAsset has it, in its
/// words (recorded in tests/recordings/v0.20.1/add_spool.json): refused
/// without `assets.write`, or into a category outside its scope, before
/// anything is read of the asset; then refused without a required field;
/// then made, 201, with BAM!'s events for its creation and its stock.
fn add(s: &Shared, body: Value) -> Response {
    let Some(adding) = s.adding.lock().unwrap().clone() else {
        return respond(&s.forbidden);
    };
    let categories: Vec<String> = body["category_ids"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|c| c.as_str().map(str::to_owned))
        .collect();
    if categories.is_empty() || categories.iter().any(|c| !adding.in_scope.contains(c)) {
        return respond(&adding.outside_scope);
    }
    let values = body["field_values"]
        .as_object()
        .cloned()
        .unwrap_or_default();
    let mut made = adding.made.clone();
    for key in &adding.required {
        let given = values
            .get(key)
            .and_then(Value::as_str)
            .is_some_and(|v| !v.trim().is_empty());
        if !given {
            let label = made["effective_fields"]
                .as_array()
                .into_iter()
                .flatten()
                .find(|f| f["field"]["key"] == key.as_str())
                .and_then(|f| f["field"]["label"].as_str())
                .unwrap_or(key)
                .to_owned();
            let words = adding
                .without_field
                .replace("{label}", &label)
                .replace("{key}", key);
            return json_response(400, &json!({ "error": words }));
        }
    }
    let n = s.seq.fetch_add(1, Ordering::SeqCst);
    let id = format!("00000000-0000-4000-8000-{n:012}");
    let at = now();
    let mut assets = s.assets.lock().unwrap();
    // Each category as the fake has it on another asset, or as BAM! names
    // it at least.
    let shown: Vec<Value> = categories
        .iter()
        .map(|c| {
            assets
                .values()
                .flat_map(|a| a["categories"].as_array().cloned().unwrap_or_default())
                .find(|k| k["id"] == c.as_str())
                .unwrap_or_else(|| json!({ "id": c, "name": format!("Category {c}") }))
        })
        .collect();
    made["asset"]["id"] = json!(id);
    made["asset"]["name"] = body["name"].clone();
    made["asset"]["created_at"] = json!(at);
    made["asset"]["updated_at"] = json!(at);
    made["asset"]["stock"] = match body.get("stock").filter(|v| v.is_object()) {
        Some(st) => json!({
            "quantity": st["quantity"].as_i64().unwrap_or(0),
            "unit": st["unit"].as_str().unwrap_or(""),
            "low_stock_threshold": st["low_stock_threshold"].clone(),
            "is_running_low": false,
        }),
        None => Value::Null,
    };
    made["categories"] = json!(shown);
    made["field_values"] = Value::Object(values);
    assets.insert(id.clone(), made.clone());
    drop(assets);
    let name = made["asset"]["name"].clone();
    notify_frame(s, "asset.created", &id, name.clone(), |_| {});
    if let Some(q) = made["asset"]["stock"]["quantity"].as_i64() {
        notify_frame(s, "asset.quantity_changed", &id, name, |p| {
            p["change"] = json!(q);
            p["quantity"] = json!(q);
        });
    }
    json_response(201, &json!({ "asset": made }))
}

/// `POST /api/v1/assets/{id}/quantity` on an asset the fake keeps, as BAM!
/// v0.20.1's handleAdjustQuantity and adjustQuantity have it, in its words
/// (recorded in tests/recordings/v0.20.1/filament.json): `adjust` or `set`,
/// never both; more than there is refused, changing nothing; a change that
/// changes nothing records nothing. The running-low flag is left as it is:
/// BAM! sets it by thresholds and pools, which the fake does not keep.
fn quantity(s: &Shared, id: &str, body: Value) -> Response {
    if *s.forbid_stock.lock().unwrap() {
        return respond(&s.forbidden);
    }
    let whole = |v: &Value| v.as_i64().filter(|_| v.is_i64() || v.is_u64());
    let (adjust, set) = (
        body.get("adjust").and_then(whole),
        body.get("set").and_then(whole),
    );
    if adjust.is_some() == set.is_some() {
        return json_response(
            400,
            &json!({ "error": "Give either adjust or set, as a whole number" }),
        );
    }
    let mut assets = s.assets.lock().unwrap();
    let a = assets.get_mut(id).expect("kept");
    let Some(was) = a["asset"]["stock"]["quantity"].as_i64() else {
        return json_response(
            400,
            &json!({ "error": "the asset's stock is not counted by quantity" }),
        );
    };
    let now = match (adjust, set) {
        (_, Some(n)) => n,
        (Some(d), _) if d < -was => {
            return json_response(
                409,
                &json!({ "error": format!("not enough stock: {was} left") }),
            );
        }
        (Some(d), _) => was + d,
        _ => unreachable!(),
    };
    if !(0..=1_000_000_000).contains(&now) {
        return json_response(
            400,
            &json!({ "error": "the quantity must be from 0 to 1000000000" }),
        );
    }
    if now != was {
        a["asset"]["stock"]["quantity"] = json!(now);
        a["asset"]["updated_at"] = json!(self::now());
    }
    let shown = a.clone();
    let name = a["asset"]["name"].clone();
    drop(assets);
    if now != was {
        let change = now - was;
        notify_frame(s, "asset.quantity_changed", id, name, |p| {
            p["change"] = json!(change);
            p["quantity"] = json!(now);
        });
    }
    json_response(200, &json!({ "asset": shown }))
}

async fn live(
    State(s): State<Arc<Shared>>,
    ws: Result<WebSocketUpgrade, WebSocketUpgradeRejection>,
    req: Request,
) -> Response {
    let pq = req
        .uri()
        .path_and_query()
        .map(|p| p.as_str().to_owned())
        .unwrap_or_default();
    s.requests.lock().unwrap().push(key("GET", &pq));
    let auth = req
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok());
    if let Some(r) = refused(&s, auth) {
        return r;
    }
    let Ok(ws) = ws else {
        // A plain request, as BAM! answers one.
        return s
            .answers
            .iter()
            .find(|(k, _)| k.starts_with("GET /api/v1/events/live"))
            .map(|(_, a)| a)
            .filter(|a| a.status == 426)
            .map(respond)
            .unwrap_or_else(|| json_response(426, &json!({"error": "Connect with a WebSocket"})));
    };
    if *s.refuse_live.lock().unwrap() {
        return json_response(503, &json!({"error": "BAM! cannot be reached"}));
    }
    s.live_opened.fetch_add(1, Ordering::SeqCst);
    // The kinds it asked for, as BAM! filters by them (internal/api/live.go):
    // none named is every kind.
    let kinds: Option<Vec<String>> = pq
        .split_once('?')
        .map(|(_, q)| q)
        .unwrap_or("")
        .split('&')
        .find_map(|p| p.strip_prefix("kinds="))
        .filter(|k| !k.is_empty())
        .map(|k| k.split(',').map(str::to_owned).collect());
    ws.on_upgrade(move |socket| serve_live(socket, s, kinds))
        .into_response()
}

async fn serve_live(mut socket: WebSocket, s: Arc<Shared>, kinds: Option<Vec<String>>) {
    let mut pushes = s.pushes.subscribe();
    if socket
        .send(Message::Text(s.hello.to_string().into()))
        .await
        .is_err()
    {
        return;
    }
    loop {
        tokio::select! {
            m = socket.recv() => {
                if !matches!(m, Some(Ok(_))) {
                    return;
                }
            }
            p = pushes.recv() => match p {
                Ok(Push::Frame(f)) => {
                    let kind = f["event"]["kind"].as_str().unwrap_or("");
                    if kinds.as_ref().is_some_and(|ks| !ks.iter().any(|k| k == kind)) {
                        continue;
                    }
                    if socket.send(Message::Text(f.to_string().into())).await.is_err() {
                        return;
                    }
                }
                Ok(Push::Drop) | Err(_) => {
                    let _ = socket.send(Message::Close(None)).await;
                    return;
                }
            }
        }
    }
}
