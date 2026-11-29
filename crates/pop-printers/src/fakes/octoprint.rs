//! A fake OctoPrint (#29), speaking its REST API as its documentation
//! (docs.octoprint.org, "Printer operations", "Job operations") gives it:
//! `/api/printer`, 409 while the printer is not connected to it, and
//! `/api/job`, behind an `X-Api-Key`; and its file API, a print uploaded
//! (`POST /api/files/local`, its name tidied as OctoPrint tidies one: spaces
//! to underscores), selected and started, or deleted.

use std::{
    net::SocketAddr,
    sync::{Arc, Mutex},
};

use std::collections::BTreeMap;

use axum::{
    Router,
    extract::{Multipart, Path, Request, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, post},
};
use serde_json::{Value, json};
use tokio::{net::TcpListener, task::JoinHandle};

struct Shared {
    /// `/api/printer`'s answer; `None` while the printer is not connected.
    printer: Mutex<Option<Value>>,
    job: Mutex<Value>,
    key: Mutex<Option<String>>,
    /// Every path asked, query included, and whether it was let in.
    asked: Mutex<Vec<(String, bool)>>,
    /// The files uploaded, by the name OctoPrint gave them.
    files: Mutex<BTreeMap<String, Vec<u8>>>,
    /// Refuse a start with these words.
    refuse_start: Mutex<Option<String>>,
}

/// A fake OctoPrint, listening until dropped.
pub struct FakeOctoPrint {
    addr: SocketAddr,
    shared: Arc<Shared>,
    task: JoinHandle<()>,
}

impl Drop for FakeOctoPrint {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// OctoPrint's printer state, with the flags named set and the rest not.
pub fn printer(text: &str, flags: &[&str]) -> Value {
    let mut f = serde_json::Map::new();
    for k in [
        "operational",
        "paused",
        "printing",
        "pausing",
        "cancelling",
        "sdReady",
        "error",
        "ready",
        "closedOrError",
    ] {
        f.insert(k.into(), json!(flags.contains(&k)));
    }
    json!({"state": {"text": text, "flags": f}, "temperature": {"tool0": {"actual": 24.0, "target": 0.0}}})
}

impl FakeOctoPrint {
    /// Start one on a free port: connected, operational, no job, no key asked.
    pub async fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("a free port");
        let addr = listener.local_addr().expect("its address");
        let shared = Arc::new(Shared {
            printer: Mutex::new(Some(printer("Operational", &["operational", "ready"]))),
            job: Mutex::new(json!({
                "job": {"file": {"name": null, "display": null, "origin": null}, "estimatedPrintTime": null},
                "progress": {"completion": null, "filepos": null, "printTime": null, "printTimeLeft": null},
                "state": "Operational",
            })),
            key: Mutex::new(None),
            asked: Mutex::new(Vec::new()),
            files: Mutex::new(BTreeMap::new()),
            refuse_start: Mutex::new(None),
        });
        let app = Router::new()
            .route("/api/printer", get(printer_state))
            .route("/api/job", get(job))
            .route("/api/files/local", post(upload))
            .route("/api/files/local/{name}", post(command).delete(delete_file))
            .layer(axum::extract::DefaultBodyLimit::disable())
            .with_state(shared.clone());
        let task = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        Self { addr, shared, task }
    }

    pub fn url(&self) -> String {
        format!("http://{}", self.addr)
    }

    /// Ask for this API key.
    pub fn require_api_key(&self, key: &str) {
        *self.shared.key.lock().unwrap() = Some(key.to_owned());
    }

    /// `/api/printer`'s answer; `None` answers 409, the printer disconnected.
    pub fn set_printer(&self, p: Option<Value>) {
        *self.shared.printer.lock().unwrap() = p;
    }

    pub fn set_job(&self, j: Value) {
        *self.shared.job.lock().unwrap() = j;
    }

    pub fn asked(&self) -> Vec<(String, bool)> {
        self.shared.asked.lock().unwrap().clone()
    }

    /// The files uploaded and still there, by the name OctoPrint gave them.
    pub fn files(&self) -> BTreeMap<String, Vec<u8>> {
        self.shared.files.lock().unwrap().clone()
    }

    /// Refuse every start with `words` (409, as OctoPrint refuses one), or
    /// stop refusing.
    pub fn refuse_starts(&self, words: Option<&str>) {
        *self.shared.refuse_start.lock().unwrap() = words.map(str::to_owned);
    }
}

fn gate(s: &Shared, req: &Request) -> Option<Response> {
    let want = s.key.lock().unwrap().clone();
    let sent = req.headers().get("X-Api-Key").and_then(|v| v.to_str().ok());
    let ok = want.as_deref().is_none_or(|w| sent == Some(w));
    let pq = req
        .uri()
        .path_and_query()
        .map(|p| p.as_str().to_owned())
        .unwrap_or_default();
    s.asked.lock().unwrap().push((pq, ok));
    // OctoPrint answers a missing or wrong key with 403.
    (!ok).then(|| (StatusCode::FORBIDDEN, "Forbidden").into_response())
}

async fn printer_state(State(s): State<Arc<Shared>>, req: Request) -> Response {
    if let Some(no) = gate(&s, &req) {
        return no;
    }
    match s.printer.lock().unwrap().clone() {
        Some(p) => axum::Json(p).into_response(),
        None => (StatusCode::CONFLICT, "Printer is not operational").into_response(),
    }
}

async fn job(State(s): State<Arc<Shared>>, req: Request) -> Response {
    if let Some(no) = gate(&s, &req) {
        return no;
    }
    axum::Json(s.job.lock().unwrap().clone()).into_response()
}

/// `POST /api/files/local`: the file as `file`; answered with where it is.
async fn upload(State(s): State<Arc<Shared>>, req: Request) -> Response {
    if let Some(no) = gate(&s, &req) {
        return no;
    }
    let Ok(mut form) = <Multipart as axum::extract::FromRequest<()>>::from_request(req, &()).await
    else {
        return (StatusCode::BAD_REQUEST, "not a form").into_response();
    };
    while let Ok(Some(field)) = form.next_field().await {
        if field.name() != Some("file") {
            continue;
        }
        let name = field.file_name().unwrap_or_default().replace(' ', "_");
        let Ok(bytes) = field.bytes().await else {
            return (StatusCode::BAD_REQUEST, "the upload broke off").into_response();
        };
        s.files.lock().unwrap().insert(name.clone(), bytes.to_vec());
        return (
            StatusCode::CREATED,
            axum::Json(json!({"done": true, "files": {"local": {"name": name, "path": name, "origin": "local"}}})),
        )
            .into_response();
    }
    (
        StatusCode::BAD_REQUEST,
        axum::Json(json!({"error": "No file included"})),
    )
        .into_response()
}

/// `POST /api/files/local/{name}`: select it, and print it if asked.
async fn command(State(s): State<Arc<Shared>>, Path(name): Path<String>, req: Request) -> Response {
    if let Some(no) = gate(&s, &req) {
        return no;
    }
    let body = axum::body::to_bytes(req.into_body(), 1 << 16)
        .await
        .unwrap_or_default();
    let cmd: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    if cmd["command"] != "select" {
        return (
            StatusCode::BAD_REQUEST,
            axum::Json(json!({"error": "Unknown command"})),
        )
            .into_response();
    }
    if !s.files.lock().unwrap().contains_key(&name) {
        return (
            StatusCode::NOT_FOUND,
            axum::Json(json!({"error": "File not found"})),
        )
            .into_response();
    }
    if let Some(words) = s.refuse_start.lock().unwrap().clone() {
        return (StatusCode::CONFLICT, axum::Json(json!({"error": words}))).into_response();
    }
    let printing = s
        .printer
        .lock()
        .unwrap()
        .as_ref()
        .and_then(|p| p.pointer("/state/flags/printing").and_then(Value::as_bool))
        .unwrap_or(false);
    if printing {
        return (
            StatusCode::CONFLICT,
            axum::Json(json!({"error": "Printer is already printing"})),
        )
            .into_response();
    }
    // Selected only, as OctoPrint does unless told to print.
    if cmd["print"] != true {
        return StatusCode::NO_CONTENT.into_response();
    }
    *s.printer.lock().unwrap() = Some(printer("Printing", &["operational", "printing"]));
    *s.job.lock().unwrap() = json!({
        "job": {"file": {"name": name, "display": name, "origin": "local"}, "estimatedPrintTime": 600.0},
        "progress": {"completion": 0.0, "filepos": 0, "printTime": 0, "printTimeLeft": 600},
        "state": "Printing",
    });
    StatusCode::NO_CONTENT.into_response()
}

/// `DELETE /api/files/local/{name}`.
async fn delete_file(
    State(s): State<Arc<Shared>>,
    Path(name): Path<String>,
    req: Request,
) -> Response {
    if let Some(no) = gate(&s, &req) {
        return no;
    }
    match s.files.lock().unwrap().remove(&name) {
        Some(_) => StatusCode::NO_CONTENT.into_response(),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}
