//! A fake Moonraker (#26): its JSON-RPC WebSocket and the HTTP API a print
//! is sent through (#28), on one real port, as Moonraker serves both.
//!
//! It answers `printer.objects.subscribe` with the fields asked for, as
//! Moonraker does, and sends `notify_status_update` with what changed when a
//! test changes its printer. It takes an upload (`POST /server/files/upload`)
//! and a start (`POST /printer/print/start`), and the print then runs on it.
//! Faults, each as a real Moonraker can show them: the connection dropped,
//! the answer slow, a message that is not JSON, the subscription refused, an
//! API key required, and a start refused.

use std::{
    collections::BTreeMap,
    net::SocketAddr,
    sync::{Arc, Mutex},
    time::Duration,
};

use axum::{
    Json, Router,
    extract::{
        Multipart, Path, Query, State,
        ws::{Message, WebSocket, WebSocketUpgrade},
    },
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::{any, delete, post},
};
use futures_util::StreamExt;
use serde_json::{Map, Value, json};
use tokio::{net::TcpListener, sync::broadcast, task::JoinHandle};

#[derive(Default)]
struct Faults {
    slow_answer: Option<Duration>,
    refuse: bool,
    api_key: Option<String>,
    /// Refuse a start, with Klipper's words.
    refuse_start: Option<String>,
}

#[derive(Clone)]
enum Push {
    Update(Value),
    Raw(String),
    Method(String),
    Drop,
}

struct Shared {
    objects: Mutex<Map<String, Value>>,
    faults: Mutex<Faults>,
    connections: Mutex<u32>,
    /// Every method a client asked for, in order: JSON-RPC methods by name,
    /// HTTP requests as "POST /printer/print/start".
    asked: Mutex<Vec<String>>,
    /// The files uploaded, by name.
    files: Mutex<BTreeMap<String, Vec<u8>>>,
    pushes: broadcast::Sender<Push>,
}

/// A fake Moonraker, listening until dropped.
pub struct FakeMoonraker {
    addr: SocketAddr,
    shared: Arc<Shared>,
    task: JoinHandle<()>,
}

impl Drop for FakeMoonraker {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl FakeMoonraker {
    /// Start one on a free port, with Klipper ready and the printer standing
    /// by.
    pub async fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("a free port");
        let addr = listener.local_addr().expect("its address");
        let shared = Arc::new(Shared {
            objects: Mutex::new(
                json!({
                    "webhooks": {"state": "ready", "state_message": "Printer is ready"},
                    "print_stats": {"state": "standby", "filename": "", "print_duration": 0.0, "message": "",
                                    "info": {"current_layer": null, "total_layer": null}},
                    "display_status": {"progress": 0.0},
                    "virtual_sdcard": {"progress": 0.0},
                })
                .as_object()
                .cloned()
                .expect("an object"),
            ),
            faults: Mutex::new(Faults::default()),
            connections: Mutex::new(0),
            asked: Mutex::new(Vec::new()),
            files: Mutex::new(BTreeMap::new()),
            pushes: broadcast::channel(256).0,
        });
        let app = Router::new()
            .route("/websocket", any(websocket))
            .route("/server/info", axum::routing::get(server_info))
            .route("/server/files/upload", post(upload))
            .route("/printer/print/start", post(start_print))
            .route("/server/files/gcodes/{name}", delete(delete_file))
            .layer(axum::extract::DefaultBodyLimit::disable())
            .with_state(shared.clone());
        let task = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        Self { addr, shared, task }
    }

    /// The address a driver connects to.
    pub fn url(&self) -> String {
        format!("ws://{}/websocket", self.addr)
    }

    /// How many connections it has accepted.
    /// Every method clients have asked for, in order: a test can say no
    /// command was ever sent.
    pub fn asked(&self) -> Vec<String> {
        self.shared.asked.lock().unwrap().clone()
    }

    pub fn connections(&self) -> u32 {
        *self.shared.connections.lock().unwrap()
    }

    /// Change the printer: each object's fields as given replace what it had,
    /// and every subscriber is sent the change.
    pub fn set(&self, update: Value) {
        merge(&mut self.shared.objects.lock().unwrap(), &update);
        let _ = self.shared.pushes.send(Push::Update(update));
    }

    /// Send every subscriber a message that is not JSON.
    pub fn send_garbage(&self) {
        let _ = self.shared.pushes.send(Push::Raw("{not json".into()));
    }

    /// Send every subscriber a bare notification, `notify_klippy_disconnected`
    /// say.
    pub fn notify(&self, method: &str) {
        let _ = self.shared.pushes.send(Push::Method(method.into()));
    }

    /// Drop every connection, as a printer switched off does.
    pub fn drop_connections(&self) {
        let _ = self.shared.pushes.send(Push::Drop);
    }

    /// Answer the subscription this late.
    pub fn answer_slowly(&self, by: Duration) {
        self.shared.faults.lock().unwrap().slow_answer = Some(by);
    }

    /// Refuse the subscription with a JSON-RPC error.
    pub fn refuse_subscriptions(&self, refuse: bool) {
        self.shared.faults.lock().unwrap().refuse = refuse;
    }

    /// Accept only connections and requests carrying this X-Api-Key.
    pub fn require_api_key(&self, key: &str) {
        self.shared.faults.lock().unwrap().api_key = Some(key.into());
    }

    /// Refuse every start with Klipper's `words`, or stop refusing.
    pub fn refuse_starts(&self, words: Option<&str>) {
        self.shared.faults.lock().unwrap().refuse_start = words.map(str::to_owned);
    }

    /// The files uploaded and still there, by name, with what they hold.
    pub fn files(&self) -> BTreeMap<String, Vec<u8>> {
        self.shared.files.lock().unwrap().clone()
    }

    /// The HTTP address the WebSocket's is beside.
    pub fn http_url(&self) -> String {
        format!("http://{}", self.addr)
    }
}

fn merge(objects: &mut Map<String, Value>, update: &Value) {
    let Some(update) = update.as_object() else {
        return;
    };
    for (name, fields) in update {
        let entry = objects.entry(name.clone()).or_insert_with(|| json!({}));
        if let (Some(have), Some(new)) = (entry.as_object_mut(), fields.as_object()) {
            for (k, v) in new {
                have.insert(k.clone(), v.clone());
            }
        }
    }
}

fn keyed(s: &Shared, headers: &HeaderMap) -> bool {
    match &s.faults.lock().unwrap().api_key {
        Some(k) => headers.get("x-api-key").and_then(|v| v.to_str().ok()) == Some(k.as_str()),
        None => true,
    }
}

/// Moonraker's error, as its HTTP API sends one.
fn moonraker_error(code: StatusCode, message: &str) -> Response {
    (
        code,
        Json(json!({"error": {"code": code.as_u16(), "message": message}})),
    )
        .into_response()
}

fn unauthorized() -> Response {
    moonraker_error(StatusCode::UNAUTHORIZED, "Unauthorized")
}

async fn websocket(
    State(s): State<Arc<Shared>>,
    headers: HeaderMap,
    ws: WebSocketUpgrade,
) -> Response {
    if !keyed(&s, &headers) {
        return unauthorized();
    }
    ws.on_upgrade(move |socket| serve(socket, s))
}

/// `GET /server/info`: whether Klipper is connected and ready.
async fn server_info(State(s): State<Arc<Shared>>, headers: HeaderMap) -> Response {
    s.asked.lock().unwrap().push("GET /server/info".into());
    if !keyed(&s, &headers) {
        return unauthorized();
    }
    let state = s
        .objects
        .lock()
        .unwrap()
        .get("webhooks")
        .and_then(|w| w.get("state"))
        .and_then(Value::as_str)
        .unwrap_or("ready")
        .to_owned();
    Json(json!({"result": {"klippy_connected": state != "startup", "klippy_state": state}}))
        .into_response()
}

/// `POST /server/files/upload`: a multipart form, the file as `file`.
async fn upload(State(s): State<Arc<Shared>>, headers: HeaderMap, mut form: Multipart) -> Response {
    s.asked
        .lock()
        .unwrap()
        .push("POST /server/files/upload".into());
    if !keyed(&s, &headers) {
        return unauthorized();
    }
    let mut root = "gcodes".to_owned();
    let mut file = None;
    while let Ok(Some(field)) = form.next_field().await {
        match field.name() {
            Some("file") => {
                let name = field.file_name().unwrap_or_default().to_owned();
                let Ok(bytes) = field.bytes().await else {
                    return moonraker_error(StatusCode::BAD_REQUEST, "the upload broke off");
                };
                file = Some((name, bytes.to_vec()));
            }
            Some("root") => root = field.text().await.unwrap_or_default(),
            _ => {}
        }
    }
    let Some((name, bytes)) = file else {
        return moonraker_error(StatusCode::BAD_REQUEST, "No file in the upload");
    };
    if root != "gcodes" || name.is_empty() {
        return moonraker_error(StatusCode::BAD_REQUEST, "Invalid root or file name");
    }
    s.files.lock().unwrap().insert(name.clone(), bytes);
    Json(json!({"result": {"item": {"path": name, "root": root}, "action": "create_file"}}))
        .into_response()
}

#[derive(serde::Deserialize)]
struct Start {
    filename: String,
}

/// `POST /printer/print/start?filename=`: start a file that is there, on a
/// printer that is not busy.
async fn start_print(
    State(s): State<Arc<Shared>>,
    headers: HeaderMap,
    Query(start): Query<Start>,
) -> Response {
    s.asked
        .lock()
        .unwrap()
        .push("POST /printer/print/start".into());
    if !keyed(&s, &headers) {
        return unauthorized();
    }
    if let Some(words) = s.faults.lock().unwrap().refuse_start.clone() {
        return moonraker_error(StatusCode::BAD_REQUEST, &words);
    }
    if !s.files.lock().unwrap().contains_key(&start.filename) {
        return moonraker_error(
            StatusCode::BAD_REQUEST,
            &format!("File not found: {}", start.filename),
        );
    }
    let busy = matches!(
        s.objects
            .lock()
            .unwrap()
            .get("print_stats")
            .and_then(|p| p.get("state"))
            .and_then(Value::as_str),
        Some("printing" | "paused")
    );
    if busy {
        return moonraker_error(StatusCode::BAD_REQUEST, "Print already in progress");
    }
    let update = json!({
        "print_stats": {"state": "printing", "filename": start.filename, "print_duration": 0.0},
        "display_status": {"progress": 0.0},
    });
    merge(&mut s.objects.lock().unwrap(), &update);
    let _ = s.pushes.send(Push::Update(update));
    Json(json!({"result": "ok"})).into_response()
}

/// `DELETE /server/files/gcodes/{name}`.
async fn delete_file(
    State(s): State<Arc<Shared>>,
    headers: HeaderMap,
    Path(name): Path<String>,
) -> Response {
    s.asked
        .lock()
        .unwrap()
        .push("DELETE /server/files/gcodes".into());
    if !keyed(&s, &headers) {
        return unauthorized();
    }
    match s.files.lock().unwrap().remove(&name) {
        Some(_) => Json(
            json!({"result": {"item": {"path": name, "root": "gcodes"}, "action": "delete_file"}}),
        )
        .into_response(),
        None => moonraker_error(
            StatusCode::NOT_FOUND,
            &format!("File {name} does not exist"),
        ),
    }
}

async fn serve(mut ws: WebSocket, s: Arc<Shared>) {
    *s.connections.lock().unwrap() += 1;
    let mut pushes = s.pushes.subscribe();
    let mut subscribed = false;
    loop {
        tokio::select! {
            m = ws.next() => {
                let Some(Ok(Message::Text(t))) = m else { return };
                let Ok(req) = serde_json::from_str::<Value>(t.as_str()) else { continue };
                if let Some(method) = req.get("method").and_then(Value::as_str) {
                    s.asked.lock().unwrap().push(method.to_owned());
                }
                if req.get("method").and_then(Value::as_str) != Some("printer.objects.subscribe") {
                    continue;
                }
                let (slow, refuse) = {
                    let f = s.faults.lock().unwrap();
                    (f.slow_answer, f.refuse)
                };
                if let Some(d) = slow {
                    tokio::time::sleep(d).await;
                }
                let id = req.get("id").cloned().unwrap_or(Value::Null);
                let answer = if refuse {
                    json!({"jsonrpc": "2.0", "error": {"code": 400, "message": "Klippy Disconnected"}, "id": id})
                } else {
                    // Only the fields asked for, as Moonraker answers.
                    let wanted = req.pointer("/params/objects").and_then(Value::as_object).cloned().unwrap_or_default();
                    let objects = s.objects.lock().unwrap().clone();
                    let mut status = Map::new();
                    for (name, fields) in wanted {
                        let have = objects.get(&name).and_then(Value::as_object).cloned().unwrap_or_default();
                        let picked: Map<String, Value> = match fields.as_array() {
                            Some(list) => list
                                .iter()
                                .filter_map(Value::as_str)
                                .filter_map(|f| have.get(f).map(|v| (f.to_owned(), v.clone())))
                                .collect(),
                            None => have,
                        };
                        status.insert(name, Value::Object(picked));
                    }
                    subscribed = true;
                    json!({"jsonrpc": "2.0", "result": {"eventtime": 1.0, "status": status}, "id": id})
                };
                if ws.send(Message::Text(answer.to_string().into())).await.is_err() {
                    return;
                }
            }
            p = pushes.recv() => {
                let out = match p {
                    Ok(Push::Update(u)) if subscribed => json!({"jsonrpc": "2.0", "method": "notify_status_update", "params": [u, 2.0]}).to_string(),
                    Ok(Push::Update(_)) => continue,
                    Ok(Push::Raw(r)) => r,
                    Ok(Push::Method(m)) => json!({"jsonrpc": "2.0", "method": m}).to_string(),
                    Ok(Push::Drop) | Err(_) => return,
                };
                if ws.send(Message::Text(out.into())).await.is_err() {
                    return;
                }
            }
        }
    }
}
