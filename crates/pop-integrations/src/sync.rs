//! Keeping what POP reads from BAM! in sync: the printers (#22) and the
//! filament (#76).
//!
//! POP opens BAM!'s live connection (`GET /api/v1/events/live`, a
//! WebSocket), filtered to a category and the kinds of event that change
//! what POP shows: for printers, created, edited, archived, restored; for
//! filament, those and a spool's weight changing. BAM! does not replay what
//! a connection missed, so POP re-reads the whole category every time it
//! connects, and every so often as a backstop. It subscribes first and reads
//! second, so a change made between the two is seen.
//!
//! An event is only a cue to read again: BAM!'s category filter takes in
//! subcategories, so an event's category does not make its asset a printer.
//! What is a printer is what the category read says.
//!
//! The printers are the category's own assets. The filament is the
//! category's and every subcategory's, since a space sorts spools by
//! material: BAM!'s asset list holds only a category's own, so POP reads
//! the tree. A subcategory made later is read by the next read, whatever
//! prompts it.

use std::{sync::Arc, time::Duration};

use futures_util::StreamExt;
use serde_json::Value;
use tokio::{net::TcpStream, sync::watch, task::JoinHandle};
use tokio_tungstenite::{
    Connector, MaybeTlsStream, WebSocketStream,
    tungstenite::{Message, client::IntoClientRequest, http::HeaderValue},
};

use crate::bam::{Asset, Bam, BamError};

/// The kinds of event that change a printer.
pub const KINDS: &[&str] = &[
    "asset.created",
    "asset.edited",
    "asset.archived",
    "asset.restored",
];

/// The kinds of event that change filament: a spool added, edited, used up
/// or brought back, and its weight or running-low flag changing.
pub const FILAMENT_KINDS: &[&str] = &[
    "asset.created",
    "asset.edited",
    "asset.archived",
    "asset.restored",
    "asset.quantity_changed",
    "asset.running_low",
    "asset.restocked",
];

/// What to follow in BAM!.
#[derive(Debug, Clone)]
pub struct Watch {
    /// The category's id.
    pub category: String,
    /// The kinds of event that prompt a read.
    pub kinds: &'static [&'static str],
    /// Whether its subcategories' assets are read too.
    pub tree: bool,
}

impl Watch {
    /// The printer category's own assets (#22).
    pub fn printers(category: impl Into<String>) -> Self {
        Self {
            category: category.into(),
            kinds: KINDS,
            tree: false,
        }
    }

    /// The filament category and its subcategories (#76).
    pub fn filament(category: impl Into<String>) -> Self {
        Self {
            category: category.into(),
            kinds: FILAMENT_KINDS,
            tree: true,
        }
    }
}

/// What POP knows of a category.
#[derive(Debug, Clone, Default)]
pub struct View {
    /// Its assets in use, as last read.
    pub assets: Vec<Asset>,
    /// The archived ones, as last read.
    pub archived: Vec<Asset>,
    /// Whether the live connection is open now.
    pub live: bool,
    /// How many times the category has been read.
    pub reads: u64,
    /// What went wrong last, if the last attempt did not work.
    pub error: Option<String>,
}

/// How often to read anyway, and how long to wait before connecting again.
#[derive(Debug, Clone, Copy)]
pub struct Options {
    pub backstop: Duration,
    pub first_retry: Duration,
    pub max_retry: Duration,
    /// How long BAM! may take to say hello.
    pub hello_within: Duration,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            backstop: Duration::from_secs(300),
            first_retry: Duration::from_secs(1),
            max_retry: Duration::from_secs(60),
            hello_within: Duration::from_secs(10),
        }
    }
}

type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;

/// An open live connection, past BAM!'s hello.
pub struct Live {
    ws: Socket,
}

impl Bam {
    /// Open the live connection for `category`'s printer events.
    pub async fn live(&self, category: &str, within: Duration) -> Result<Live, BamError> {
        self.live_for(&Watch::printers(category), within).await
    }

    /// Open the live connection for what `watch` follows.
    pub async fn live_for(&self, watch: &Watch, within: Duration) -> Result<Live, BamError> {
        let ws_base = if let Some(rest) = self.base().strip_prefix("https://") {
            format!("wss://{rest}")
        } else if let Some(rest) = self.base().strip_prefix("http://") {
            format!("ws://{rest}")
        } else {
            return Err(BamError::Unexpected(format!(
                "{}: not an http(s) address",
                self.base()
            )));
        };
        let url = format!(
            "{ws_base}/api/v1/events/live?kinds={}&categories={}",
            watch.kinds.join(","),
            crate::bam::enc(&watch.category)
        );
        let mut req = url
            .as_str()
            .into_client_request()
            .map_err(|e| BamError::Unexpected(format!("{url}: {e}")))?;
        req.headers_mut().insert(
            "Authorization",
            HeaderValue::from_str(&format!("Bearer {}", self.token()))
                .map_err(|_| BamError::Unexpected("the token is not a valid header".into()))?,
        );
        let connector = connector().map_err(|e| {
            BamError::Unreachable(format!("this machine's trusted certificates: {e}"))
        })?;
        // Within the same time as the hello: a BAM! (or a proxy) that takes the
        // connection and never finishes the handshake must not hold the live
        // connection open for ever, waiting.
        let connect =
            tokio_tungstenite::connect_async_tls_with_config(req, None, false, Some(connector));
        let (mut ws, _) = tokio::time::timeout(within, connect)
            .await
            .map_err(|_| BamError::Unreachable("the live connection did not open".into()))?
            .map_err(|e| match e {
                tokio_tungstenite::tungstenite::Error::Http(r) if r.status() == 401 => {
                    BamError::Token("the live connection was refused".into())
                }
                tokio_tungstenite::tungstenite::Error::Http(r) if r.status() == 403 => {
                    BamError::Permission("the live connection needs events.read".into())
                }
                other => BamError::Unreachable(format!("the live connection: {other}")),
            })?;
        // BAM! says hello first; until it has, nothing is subscribed.
        let hello = tokio::time::timeout(within, next_json(&mut ws))
            .await
            .map_err(|_| {
                BamError::Unreachable("BAM! did not say hello on the live connection".into())
            })?;
        match hello {
            Some(v) if v["type"] == "hello" => Ok(Live { ws }),
            Some(v) => Err(BamError::Unexpected(format!(
                "the live connection opened with {v}"
            ))),
            None => Err(BamError::Unreachable(
                "the live connection closed before hello".into(),
            )),
        }
    }
}

impl Live {
    /// The next event's kind, or None when the connection has ended.
    pub async fn next_event(&mut self) -> Option<String> {
        loop {
            let v = next_json(&mut self.ws).await?;
            if v["type"] == "event" {
                return Some(v["event"]["kind"].as_str().unwrap_or("").to_owned());
            }
            // An error or anything else BAM! says is not an event: carry on.
        }
    }
}

/// The next JSON text message, or None when the connection ends.
async fn next_json(ws: &mut Socket) -> Option<Value> {
    loop {
        match ws.next().await? {
            Ok(Message::Text(t)) => match serde_json::from_str(&t) {
                Ok(v) => return Some(v),
                Err(_) => continue,
            },
            Ok(Message::Close(_)) | Err(_) => return None,
            Ok(_) => continue,
        }
    }
}

/// TLS with this build's one crypto provider, named rather than looked up:
/// a process with two providers compiled in cannot pick a default.
///
/// It trusts what this machine trusts, as POP's HTTP requests do: a BAM! or
/// go2rtc whose certificate the space's own authority signed is trusted once
/// that authority is installed (on Debian, update-ca-certificates). A list
/// of public authorities compiled into POP left the live connection failing
/// where every request beside it worked.
pub(crate) fn connector() -> Result<Connector, rustls::Error> {
    Ok(Connector::Rustls(Arc::new(rustls_config()?)))
}

/// TLS that trusts what this machine trusts, for every connection POP opens
/// that is not an HTTP request: BAM!'s WebSocket, and the space's broker
/// (crate::css_device).
pub(crate) fn rustls_config() -> Result<rustls::ClientConfig, rustls::Error> {
    use rustls_platform_verifier::BuilderVerifierExt;
    Ok(rustls::ClientConfig::builder_with_provider(Arc::new(
        rustls::crypto::aws_lc_rs::default_provider(),
    ))
    .with_safe_default_protocol_versions()?
    .with_platform_verifier()?
    .with_no_client_auth())
}

/// Keep `category`'s printers in sync, until the returned task is aborted.
pub fn spawn(bam: Bam, category: String, opts: Options) -> (watch::Receiver<View>, JoinHandle<()>) {
    spawn_watch(bam, Watch::printers(category), opts)
}

/// Keep what `what` follows in sync, until the returned task is aborted.
pub fn spawn_watch(
    bam: Bam,
    what: Watch,
    opts: Options,
) -> (watch::Receiver<View>, JoinHandle<()>) {
    let (tx, rx) = watch::channel(View::default());
    let task = tokio::spawn(run(bam, what, opts, tx));
    (rx, task)
}

/// The categories to read for `what`: its own, and with `tree`, every one
/// below it.
async fn categories(bam: &Bam, what: &Watch) -> Result<Vec<String>, BamError> {
    if !what.tree {
        return Ok(vec![what.category.clone()]);
    }
    let all = bam.categories().await?;
    let mut ids = vec![what.category.clone()];
    // Breadth first, by parent: a loop in the tree (which BAM! refuses) would
    // still end, since each id is taken once.
    let mut i = 0;
    while i < ids.len() {
        let parent = ids[i].clone();
        for c in &all {
            if c.parent_id.as_deref() == Some(parent.as_str()) && !ids.contains(&c.id) {
                ids.push(c.id.clone());
            }
        }
        i += 1;
    }
    Ok(ids)
}

/// Each asset once, in the order first read: one in two subcategories is
/// listed under both.
fn once(lists: Vec<Vec<Asset>>) -> Vec<Asset> {
    let mut seen = std::collections::HashSet::new();
    lists
        .into_iter()
        .flatten()
        .filter(|a| seen.insert(a.asset.id.clone()))
        .collect()
}

async fn read(bam: &Bam, what: &Watch, tx: &watch::Sender<View>) -> Result<(), BamError> {
    let mut assets = Vec::new();
    let mut archived = Vec::new();
    for c in categories(bam, what).await? {
        assets.push(bam.assets(&c, false).await?);
        archived.push(bam.assets(&c, true).await?);
    }
    let (assets, archived) = (once(assets), once(archived));
    tx.send_modify(|v| {
        v.assets = assets;
        v.archived = archived;
        v.reads += 1;
        v.error = None;
    });
    Ok(())
}

async fn run(bam: Bam, what: Watch, opts: Options, tx: watch::Sender<View>) {
    let mut wait = opts.first_retry;
    loop {
        match bam.live_for(&what, opts.hello_within).await {
            Ok(mut live) => {
                // Subscribed: now read, so nothing between the two is missed.
                tx.send_modify(|v| v.live = true);
                if let Err(e) = read(&bam, &what, &tx).await {
                    tx.send_modify(|v| v.error = Some(e.to_string()));
                }
                wait = opts.first_retry;
                let mut backstop = tokio::time::interval(opts.backstop);
                backstop.tick().await;
                loop {
                    tokio::select! {
                        e = live.next_event() => {
                            if e.is_none() {
                                break;
                            }
                            if let Err(e) = read(&bam, &what, &tx).await {
                                tx.send_modify(|v| v.error = Some(e.to_string()));
                            }
                        }
                        _ = backstop.tick() => {
                            if let Err(e) = read(&bam, &what, &tx).await {
                                tx.send_modify(|v| v.error = Some(e.to_string()));
                            }
                        }
                    }
                }
                tx.send_modify(|v| v.live = false);
            }
            Err(e) => {
                // Not connected: what is known stays, said to be stale.
                tx.send_modify(|v| {
                    v.live = false;
                    v.error = Some(e.to_string());
                });
            }
        }
        tokio::time::sleep(wait).await;
        wait = (wait * 2).min(opts.max_retry);
    }
}
