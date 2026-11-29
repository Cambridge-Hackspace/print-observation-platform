//! Prints waiting to be sent (#40): each member's uploads, kept on disk beside
//! the database until they are sent, deleted, or expire.
//!
//! A print's file is `files/prints/<id>`, and each plate's picture, when its
//! slicer drew one, `files/prints/<id>.plate-<n>.png`; both are in a backup
//! (crate::backup). The database row holds what the slicer wrote into the
//! file (pop_gcode), read once, when it is stored.
//!
//! A member sees, and deletes, only their own prints. Admins see and delete
//! everyone's. Someone else's print is not found, as one that does not exist.
//!
//! Prints arrive from a slicer (crate::slicer_upload, #37) and from the
//! browser ([`upload`], #41). Either way the file streams to `uploads/` under
//! the data directory ([`arrive`]), beside the files directory so a
//! half-arrived upload is never in a backup, and is refused one byte past
//! `[prints].max_file_mb`. Then it is stored ([`store`]).
//!
//! Limits (config::Prints): the largest file, all of one member's waiting
//! prints together, and how many they may have waiting. A print unsent after
//! `keep_days` expires: its files are deleted, and its row stays, listed to
//! its owner as expired, until they dismiss it.

use std::{
    io::Read,
    path::{Path, PathBuf},
    time::Duration,
};

use axum::{
    Extension, Json,
    body::{Body, Bytes},
    extract::{Path as UrlPath, State},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
};
use futures_util::{Stream, StreamExt};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use sqlx::SqlitePool;
use tokio::task::JoinHandle;
use ts_rs::TS;

use crate::{
    AppState,
    api::{
        ApiError, AuditKind, Print, PrintFilament, PrintFormat, PrintOwner, PrintPlate, Role, User,
    },
    audit::{self, Actor, Event},
    config,
    users::now,
};

/// Under the files directory.
pub const PRINTS_DIR: &str = "prints";
/// How long a print being sent (#45) is held for its send: one held longer
/// was left by a POP stopped mid-send, and is free again.
pub const SENDING_FOR: i64 = 600;
/// Where uploads arrive, under the data directory.
pub const UPLOADS_DIR: &str = "uploads";
/// The header the browser names its upload in (#41), percent-encoded as
/// JavaScript's `encodeURIComponent` writes it, since a header is ASCII and a
/// file's name need not be.
pub const FILENAME_HEADER: &str = "x-filename";
/// How often waiting prints are checked for expiry.
pub const SWEEP_EVERY: Duration = Duration::from_secs(10 * 60);
/// The largest picture of a plate kept.
const THUMBNAIL_BYTES: u64 = 1 << 20;
/// How much G-code a `.gcode.3mf` may hold, decompressed, for each byte of
/// the archive: deflate shrinks G-code about fivefold, so this is room to
/// spare and still a bound.
const INFLATION: u64 = 16;

/// Why a print was not stored.
#[derive(Debug)]
pub enum StoreError {
    /// Not a print POP keeps, in words for whoever uploaded it.
    Refused(String),
    /// Within what POP keeps, past what this member may have waiting.
    Full(String),
    Io(std::io::Error),
    Database(sqlx::Error),
}

impl std::fmt::Display for StoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Refused(why) | Self::Full(why) => f.write_str(why),
            Self::Io(e) => write!(f, "the print could not be kept: {e}"),
            Self::Database(e) => write!(f, "the print could not be recorded: {e}"),
        }
    }
}

impl From<sqlx::Error> for StoreError {
    fn from(e: sqlx::Error) -> Self {
        Self::Database(e)
    }
}

impl From<std::io::Error> for StoreError {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e)
    }
}

/// Where uploads arrive for `files_dir`: `uploads/` beside it.
pub fn uploads_dir(files_dir: &Path) -> PathBuf {
    files_dir
        .parent()
        .map_or_else(|| PathBuf::from(UPLOADS_DIR), |d| d.join(UPLOADS_DIR))
}

/// An upload being written, deleted unless [`store`] moved it into place.
pub struct Arriving(Option<PathBuf>);

impl Arriving {
    /// Where it is being written.
    pub fn path(&self) -> &Path {
        self.0.as_deref().expect("an arriving upload has its path")
    }
}

impl Drop for Arriving {
    fn drop(&mut self) {
        if let Some(p) = self.0.take() {
            let _ = std::fs::remove_file(p);
        }
    }
}

/// Why an upload did not arrive, for whoever sent it.
#[derive(Debug)]
pub enum ArriveError {
    /// Past `[prints].max_file_mb`, at this many MB.
    TooLarge(u64),
    /// The body broke off.
    Broken(String),
    Io(std::io::Error),
}

impl ArriveError {
    pub fn status(&self) -> StatusCode {
        match self {
            Self::TooLarge(_) => StatusCode::PAYLOAD_TOO_LARGE,
            Self::Broken(_) => StatusCode::BAD_REQUEST,
            Self::Io(_) => StatusCode::SERVICE_UNAVAILABLE,
        }
    }
}

impl std::fmt::Display for ArriveError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::TooLarge(mb) => write!(f, "a print may be at most {mb} MB"),
            Self::Broken(e) => write!(f, "the upload did not arrive whole: {e}"),
            Self::Io(e) => write!(f, "the upload could not be kept: {e}"),
        }
    }
}

/// Write `body` to a new file in `dir`, refusing it one byte past `limit`:
/// what has arrived is deleted then, and whenever the result is dropped
/// unstored.
pub async fn arrive<S, E>(mut body: S, dir: &Path, limit: u64) -> Result<Arriving, ArriveError>
where
    S: Stream<Item = Result<Bytes, E>> + Unpin,
    E: std::fmt::Display,
{
    use tokio::io::AsyncWriteExt;
    tokio::fs::create_dir_all(dir)
        .await
        .map_err(ArriveError::Io)?;
    let path = dir.join(format!("{}.part", hex::encode(rand::random::<[u8; 16]>())));
    let arriving = Arriving(Some(path.clone()));
    let mut out = tokio::fs::File::create(&path)
        .await
        .map_err(ArriveError::Io)?;
    let mut n: u64 = 0;
    while let Some(chunk) = body.next().await {
        let c = chunk.map_err(|e| ArriveError::Broken(e.to_string()))?;
        n += c.len() as u64;
        if n > limit {
            return Err(ArriveError::TooLarge(limit / 1024 / 1024));
        }
        out.write_all(&c).await.map_err(ArriveError::Io)?;
    }
    out.flush().await.map_err(ArriveError::Io)?;
    Ok(arriving)
}

/// `value` as `encodeURIComponent` wrote it, decoded: None if it is not
/// percent-encoded UTF-8.
fn unescape(value: &[u8]) -> Option<String> {
    let mut out = Vec::with_capacity(value.len());
    let mut i = 0;
    while i < value.len() {
        match value[i] {
            b'%' => {
                let hex = value.get(i + 1..i + 3)?;
                let hex = std::str::from_utf8(hex).ok()?;
                out.push(u8::from_str_radix(hex, 16).ok()?);
                i += 3;
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8(out).ok()
}

/// The name to show for an upload: its last path component, trimmed, at most
/// 255 characters, and what kind of print its ending says it is.
fn named(filename: &str) -> Result<(String, PrintFormat), StoreError> {
    let base = filename
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or_default()
        .trim();
    let base: String = base.chars().filter(|c| !c.is_control()).collect();
    let lower = base.to_ascii_lowercase();
    let (format, ending) = if lower.ends_with(".gcode.3mf") {
        (PrintFormat::Gcode3mf, ".gcode.3mf".len())
    } else if lower.ends_with(".gcode") {
        (PrintFormat::Gcode, ".gcode".len())
    } else if lower.ends_with(".bgcode") {
        (PrintFormat::Bgcode, ".bgcode".len())
    } else {
        return Err(StoreError::Refused(format!(
            "POP keeps sliced prints, .gcode, .bgcode and .gcode.3mf files: {base:?} is none of them"
        )));
    };
    // The ending is ASCII, so it is the last `ending` bytes.
    let (stem, ending) = base.split_at(base.len() - ending);
    if stem.trim().is_empty() {
        return Err(StoreError::Refused("the file has no name".into()));
    }
    // At most 255 characters, the ending kept.
    let stem: String = stem.chars().take(255 - ending.len()).collect();
    Ok((format!("{stem}{ending}"), format))
}

/// A plate as read, with its picture if the slicer drew one.
/// A plate as read: what its slicer wrote, its picture, and its drawing
/// (#95), stored.
type ReadPlate = (PrintPlate, Option<Vec<u8>>, Option<Vec<u8>>);

/// What the slicer wrote into a print, and the file's SHA-256, read from
/// `file` in one pass for G-code and two for an archive.
fn read_print(
    file: &Path,
    format: PrintFormat,
    bytes: u64,
) -> Result<(Vec<ReadPlate>, String), StoreError> {
    let mut hash = Sha256::new();
    let mut f = std::fs::File::open(file)?;
    let mut buf = vec![0; 256 * 1024];
    let mut scanner = pop_gcode::Scanner::new();
    let mut tracer = pop_gcode::Tracer::new(pop_gcode::drawing::Limits::default());
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hash.update(&buf[..n]);
        if format == PrintFormat::Gcode {
            scanner.push(&buf[..n]);
            tracer.push(&buf[..n]);
        }
    }
    let sha256 = hex::encode(hash.finalize());
    let plates = match format {
        PrintFormat::Gcode => vec![(plate(1, scanner.finish(), false), None, drawn(tracer))],
        PrintFormat::Bgcode => {
            let b = pop_gcode::read_bgcode(
                std::io::BufReader::new(std::fs::File::open(file)?),
                THUMBNAIL_BYTES,
            )
            .map_err(|e| StoreError::Refused(e.to_string()))?;
            let has = b.thumbnail.is_some();
            // Binary G-code's moves are compressed, and not read: it has no
            // drawing.
            vec![(plate(1, b.metadata, has), b.thumbnail, None)]
        }
        PrintFormat::Gcode3mf => {
            let limits = pop_gcode::Limits {
                gcode_bytes: bytes.saturating_mul(INFLATION),
                thumbnail_bytes: THUMBNAIL_BYTES,
            };
            let plates = pop_gcode::read_3mf(std::fs::File::open(file)?, &limits)
                .map_err(|e| StoreError::Refused(e.to_string()))?;
            let mut read = Vec::with_capacity(plates.len());
            for p in plates {
                let has = p.thumbnail.is_some();
                // Each plate's G-code again, for its drawing: read already
                // once whole, so it is there to read.
                let mut t = pop_gcode::Tracer::new(pop_gcode::drawing::Limits::default());
                let drawing = pop_gcode::extract_plate(
                    std::fs::File::open(file)?,
                    p.index,
                    limits.gcode_bytes,
                    |piece| t.push(piece),
                )
                .ok()
                .and_then(|()| drawn(t));
                read.push((plate(p.index, p.metadata, has), p.thumbnail, drawing));
            }
            read
        }
    };
    Ok((plates, sha256))
}

/// A plate's drawing, stored, if it has one: a file too large to draw, or
/// that extrudes nothing, has none, and is shown without (#95).
fn drawn(t: pop_gcode::Tracer) -> Option<Vec<u8>> {
    match t.finish() {
        Ok(d) => Some(d.encode()),
        Err(e) => {
            tracing::info!("a print with no drawing: {e}");
            None
        }
    }
}

fn plate(index: u32, m: pop_gcode::Metadata, has_thumbnail: bool) -> PrintPlate {
    use pop_gcode::SlicerKind as K;
    PrintPlate {
        index,
        slicer: m.slicer.map(|s| {
            let name = match s.kind {
                K::PrusaSlicer => "PrusaSlicer".to_owned(),
                K::SuperSlicer => "SuperSlicer".to_owned(),
                K::OrcaSlicer => "OrcaSlicer".to_owned(),
                K::BambuStudio => "Bambu Studio".to_owned(),
                K::Cura => "Cura".to_owned(),
                K::Other(name) => name,
            };
            match s.version {
                Some(v) => format!("{name} {v}"),
                None => name,
            }
        }),
        printer_model: m.printer_model,
        nozzles_mm: m.nozzles_mm,
        estimated_seconds: m.estimated_seconds,
        filaments: m
            .filaments
            .into_iter()
            .map(|f| PrintFilament {
                slot: f.slot as u32,
                material: f.material,
                color: f.color,
                grams: f.grams,
            })
            .collect(),
        total_grams: m.total_grams,
        has_thumbnail,
    }
}

pub(crate) fn file_of(files_dir: &Path, id: &str) -> PathBuf {
    files_dir.join(PRINTS_DIR).join(id)
}

fn thumbnail_of(files_dir: &Path, id: &str, plate: u32) -> PathBuf {
    files_dir
        .join(PRINTS_DIR)
        .join(format!("{id}.plate-{plate}.png"))
}

/// Where a plate's drawing is kept until it is sent (#95).
pub(crate) fn drawing_of(files_dir: &Path, id: &str, plate: u32) -> PathBuf {
    files_dir
        .join(PRINTS_DIR)
        .join(format!("{id}.plate-{plate}.drawing"))
}

/// Delete a print's files: its own, and every plate's picture and drawing.
pub(crate) async fn remove_files(files_dir: &Path, id: &str, plates: &[PrintPlate]) {
    let _ = tokio::fs::remove_file(file_of(files_dir, id)).await;
    for p in plates {
        if p.has_thumbnail {
            let _ = tokio::fs::remove_file(thumbnail_of(files_dir, id, p.index)).await;
        }
        let _ = tokio::fs::remove_file(drawing_of(files_dir, id, p.index)).await;
    }
}

/// Keep the upload at `file`, named `filename` by its uploader, as a print
/// `owner` waits to send. `file` is moved, not copied: it must be on the
/// files directory's filesystem, and is gone once this returns `Ok`.
pub async fn store(
    db: &SqlitePool,
    files_dir: &Path,
    limits: &config::Prints,
    owner: &User,
    filename: &str,
    file: &Path,
) -> Result<Print, StoreError> {
    let (filename, format) = named(filename)?;
    let bytes = tokio::fs::metadata(file).await?.len();
    if bytes == 0 {
        return Err(StoreError::Refused(format!("{filename} is empty")));
    }
    if bytes > limits.max_file_bytes() {
        return Err(StoreError::Refused(format!(
            "{filename} is {} MB; a print may be at most {} MB",
            bytes.div_ceil(1024 * 1024),
            limits.max_file_mb
        )));
    }
    let path = file.to_owned();
    let (plates, sha256) = tokio::task::spawn_blocking(move || read_print(&path, format, bytes))
        .await
        .map_err(|e| StoreError::Io(std::io::Error::other(e)))??;

    let id = hex::encode(rand::random::<[u8; 16]>());
    tokio::fs::create_dir_all(files_dir.join(PRINTS_DIR)).await?;
    tokio::fs::rename(file, file_of(files_dir, &id)).await?;
    let all: Vec<PrintPlate> = plates.iter().map(|(p, _, _)| p.clone()).collect();
    for (p, png, drawing) in &plates {
        let wrote = async {
            if let Some(png) = png {
                tokio::fs::write(thumbnail_of(files_dir, &id, p.index), png).await?;
            }
            if let Some(d) = drawing {
                tokio::fs::write(drawing_of(files_dir, &id, p.index), d).await?;
            }
            Ok::<(), std::io::Error>(())
        };
        if let Err(e) = wrote.await {
            remove_files(files_dir, &id, &all).await;
            return Err(e.into());
        }
    }
    let plates = all;
    let created_at = now();
    let print = Print {
        id: id.clone(),
        owner: PrintOwner {
            id: owner.id,
            name: owner.name.clone(),
        },
        filename,
        format,
        bytes,
        created_at,
        expires_at: created_at + limits.keep_secs(),
        expired_at: None,
        plates,
        tell_me: Some(false),
    };
    match record(db, limits, &print, &sha256, owner).await {
        Ok(true) => Ok(print),
        Ok(false) => {
            remove_files(files_dir, &id, &print.plates).await;
            Err(StoreError::Full(format!(
                "you have as many prints waiting as you may: at most {} prints, \
                 {} MB together. Send or delete one first",
                limits.max_waiting, limits.member_mb
            )))
        }
        Err(e) => {
            remove_files(files_dir, &id, &print.plates).await;
            Err(e.into())
        }
    }
}

/// The row and its audit entry, if the owner's waiting prints leave room:
/// one statement checks and inserts, so two uploads at once cannot both take
/// the last place.
async fn record(
    db: &SqlitePool,
    limits: &config::Prints,
    print: &Print,
    sha256: &str,
    owner: &User,
) -> Result<bool, sqlx::Error> {
    let mut tx = db.begin().await?;
    let format = match print.format {
        PrintFormat::Gcode => "gcode",
        PrintFormat::Gcode3mf => "gcode.3mf",
        PrintFormat::Bgcode => "bgcode",
    };
    let plates = serde_json::to_string(&print.plates).expect("plates serialize");
    let done = sqlx::query(
        "INSERT INTO prints (id, user_id, filename, format, bytes, sha256, plates, created_at, expires_at)
         SELECT ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9
          WHERE (SELECT COUNT(*) FROM prints WHERE user_id = ?2 AND expired_at IS NULL) < ?10
            AND (SELECT COALESCE(SUM(bytes), 0) FROM prints WHERE user_id = ?2 AND expired_at IS NULL) + ?5 <= ?11",
    )
    .bind(&print.id)
    .bind(owner.id)
    .bind(&print.filename)
    .bind(format)
    .bind(print.bytes as i64)
    .bind(sha256)
    .bind(&plates)
    .bind(print.created_at)
    .bind(print.expires_at)
    .bind(i64::from(limits.max_waiting))
    .bind(limits.member_bytes() as i64)
    .execute(&mut *tx)
    .await?;
    if done.rows_affected() == 0 {
        return Ok(false);
    }
    audit::record(
        &mut tx,
        &Actor::user(owner.id, &owner.name),
        Event {
            kind: AuditKind::PrintStored,
            printer: None,
            subject: Some((owner.id, &owner.name)),
            summary: format!("{} stored the print {:?}", owner.name, print.filename),
        },
    )
    .await?;
    tx.commit().await?;
    Ok(true)
}

// ---- reading them back --------------------------------------------------------

type Row = (
    String,
    i64,
    String,
    String,
    String,
    i64,
    String,
    i64,
    i64,
    Option<i64>,
    bool,
);

const SELECT: &str = "SELECT p.id, p.user_id, u.name, p.filename, p.format, p.bytes, p.plates,
        p.created_at, p.expires_at, p.expired_at, p.tell_me
   FROM prints p JOIN users u ON u.id = p.user_id";

fn print_of(r: Row) -> Print {
    let (
        id,
        user_id,
        name,
        filename,
        format,
        bytes,
        plates,
        created_at,
        expires_at,
        expired_at,
        tell_me,
    ) = r;
    Print {
        id,
        owner: PrintOwner { id: user_id, name },
        filename,
        format: match format.as_str() {
            "gcode.3mf" => PrintFormat::Gcode3mf,
            "bgcode" => PrintFormat::Bgcode,
            _ => PrintFormat::Gcode,
        },
        bytes: bytes as u64,
        created_at,
        expires_at,
        expired_at,
        // Written by this module from the same type; a row that does not read
        // shows no plates rather than hiding the print.
        plates: serde_json::from_str(&plates).unwrap_or_default(),
        tell_me: Some(tell_me),
    }
}

/// `p` as a member is shown it: with no personal messages (#70), there is
/// no telling anyone.
fn shown(state: &AppState, mut p: Print) -> Print {
    if state.messages.is_none() {
        p.tell_me = None;
    }
    p
}

/// The print `id`, if `me` may see it: their own, or anyone's to an admin.
pub async fn visible(db: &SqlitePool, me: &User, id: &str) -> Result<Option<Print>, sqlx::Error> {
    let row: Option<Row> =
        sqlx::query_as(&format!("{SELECT} WHERE p.id = ? AND (p.user_id = ? OR ?)"))
            .bind(id)
            .bind(me.id)
            .bind(me.role == Role::Admin)
            .fetch_optional(db)
            .await?;
    Ok(row.map(print_of))
}

fn error(code: StatusCode, msg: impl Into<String>) -> Response {
    (code, Json(ApiError { error: msg.into() })).into_response()
}

fn not_found() -> Response {
    error(StatusCode::NOT_FOUND, "you have no such print")
}

/// `POST /api/prints`, from the browser (#41): the file is the body, as
/// `application/octet-stream` (access::FILE_BODIES), and its name is in
/// [`FILENAME_HEADER`]. Answers the print as stored, with what POP read from
/// it, for the page to show.
pub async fn upload(
    State(state): State<AppState>,
    Extension(me): Extension<User>,
    headers: HeaderMap,
    body: Body,
) -> Response {
    let Some(files_dir) = state.files_dir.clone() else {
        return error(StatusCode::SERVICE_UNAVAILABLE, "this POP keeps no files");
    };
    let Some(name) = headers.get(FILENAME_HEADER) else {
        return error(StatusCode::BAD_REQUEST, "the upload has no file name");
    };
    let Some(name) = unescape(name.as_bytes()) else {
        return error(
            StatusCode::BAD_REQUEST,
            "the file name is not percent-encoded UTF-8",
        );
    };
    let arriving = match arrive(
        body.into_data_stream(),
        &uploads_dir(&files_dir),
        state.prints.max_file_bytes(),
    )
    .await
    {
        Ok(a) => a,
        Err(e) => return error(e.status(), e.to_string()),
    };
    match store(
        &state.db,
        &files_dir,
        &state.prints,
        &me,
        &name,
        arriving.path(),
    )
    .await
    {
        Ok(print) => (StatusCode::CREATED, Json(shown(&state, print))).into_response(),
        Err(StoreError::Refused(why)) => error(StatusCode::BAD_REQUEST, why),
        Err(StoreError::Full(why)) => error(StatusCode::CONFLICT, why),
        Err(e) => error(StatusCode::SERVICE_UNAVAILABLE, e.to_string()),
    }
}

/// `GET /api/prints`: the signed-in person's own prints, waiting and
/// expired, newest first.
pub async fn mine(State(state): State<AppState>, Extension(me): Extension<User>) -> Response {
    let rows: Result<Vec<Row>, _> = sqlx::query_as(&format!(
        "{SELECT} WHERE p.user_id = ? ORDER BY p.created_at DESC, p.id"
    ))
    .bind(me.id)
    .fetch_all(&state.db)
    .await;
    match rows {
        Ok(rows) => Json(
            rows.into_iter()
                .map(|r| shown(&state, print_of(r)))
                .collect::<Vec<_>>(),
        )
        .into_response(),
        Err(e) => error(StatusCode::SERVICE_UNAVAILABLE, e.to_string()),
    }
}

/// `GET /api/admin/prints`: everyone's, newest first.
pub async fn everyone(State(state): State<AppState>) -> Response {
    let rows: Result<Vec<Row>, _> =
        sqlx::query_as(&format!("{SELECT} ORDER BY p.created_at DESC, p.id"))
            .fetch_all(&state.db)
            .await;
    match rows {
        Ok(rows) => Json(
            rows.into_iter()
                .map(|r| shown(&state, print_of(r)))
                .collect::<Vec<_>>(),
        )
        .into_response(),
        Err(e) => error(StatusCode::SERVICE_UNAVAILABLE, e.to_string()),
    }
}

/// `GET /api/prints/{id}`.
pub async fn one(
    State(state): State<AppState>,
    Extension(me): Extension<User>,
    UrlPath(id): UrlPath<String>,
) -> Response {
    match visible(&state.db, &me, &id).await {
        Ok(Some(p)) => Json(shown(&state, p)).into_response(),
        Ok(None) => not_found(),
        Err(e) => error(StatusCode::SERVICE_UNAVAILABLE, e.to_string()),
    }
}

/// `GET /api/prints/{id}/plates/{index}/thumbnail`: the slicer's picture of
/// a plate, while the print waits.
pub async fn thumbnail(
    State(state): State<AppState>,
    Extension(me): Extension<User>,
    UrlPath((id, index)): UrlPath<(String, u32)>,
) -> Response {
    let Some(files_dir) = state.files_dir.clone() else {
        return not_found();
    };
    let print = match visible(&state.db, &me, &id).await {
        Ok(Some(p)) => p,
        Ok(None) => return not_found(),
        Err(e) => return error(StatusCode::SERVICE_UNAVAILABLE, e.to_string()),
    };
    let drawn = print.expired_at.is_none()
        && print
            .plates
            .iter()
            .any(|p| p.index == index && p.has_thumbnail);
    if !drawn {
        return error(StatusCode::NOT_FOUND, "that plate has no picture");
    }
    match tokio::fs::read(thumbnail_of(&files_dir, &print.id, index)).await {
        Ok(png) => (
            [
                (header::CONTENT_TYPE, "image/png"),
                // Served as the PNG it was checked to start as, and as
                // nothing a browser might guess instead.
                (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
                (header::CACHE_CONTROL, "private, max-age=3600"),
            ],
            Body::from(png),
        )
            .into_response(),
        Err(e) => error(StatusCode::SERVICE_UNAVAILABLE, e.to_string()),
    }
}

/// `DELETE /api/prints/{id}`: delete a waiting print, its owner's or, by an
/// `PUT /api/prints/{id}/tell-me`.
#[derive(Debug, Clone, Deserialize, TS)]
pub struct TellMe {
    pub on: bool,
}

/// `PUT /api/prints/{id}/tell-me` (#62): whether the owner is sent a
/// personal message when their print is done or needs a hand. Their own
/// print only, while it waits: once sent, it goes with it.
pub async fn tell_me(
    State(state): State<AppState>,
    Extension(me): Extension<User>,
    UrlPath(id): UrlPath<String>,
    body: Result<Json<TellMe>, axum::extract::rejection::JsonRejection>,
) -> Response {
    let Json(body) = match body {
        Ok(b) => b,
        Err(e) => return error(StatusCode::BAD_REQUEST, e.body_text()),
    };
    if state.messages.is_none() {
        return error(
            StatusCode::CONFLICT,
            "POP doesn't send personal messages here, so it can't tell you.",
        );
    }
    let set = sqlx::query(
        "UPDATE prints SET tell_me = ? WHERE id = ? AND user_id = ? AND expired_at IS NULL",
    )
    .bind(body.on)
    .bind(&id)
    .bind(me.id)
    .execute(&state.db)
    .await;
    match set {
        Ok(r) if r.rows_affected() > 0 => StatusCode::NO_CONTENT.into_response(),
        Ok(_) => not_found(),
        Err(e) => error(StatusCode::SERVICE_UNAVAILABLE, e.to_string()),
    }
}

/// admin, anyone's; or dismiss the notice of one that expired.
pub async fn delete(
    State(state): State<AppState>,
    Extension(me): Extension<User>,
    UrlPath(id): UrlPath<String>,
) -> Response {
    let Some(files_dir) = state.files_dir.clone() else {
        return not_found();
    };
    let done = async {
        let mut tx = state.db.begin().await?;
        let row: Option<Row> =
            sqlx::query_as(&format!("{SELECT} WHERE p.id = ? AND (p.user_id = ? OR ?)"))
                .bind(&id)
                .bind(me.id)
                .bind(me.role == Role::Admin)
                .fetch_optional(&mut *tx)
                .await?;
        let Some(print) = row.map(print_of) else {
            return Ok(None);
        };
        let gone = sqlx::query(
            "DELETE FROM prints WHERE id = ? AND (sending_at IS NULL OR sending_at < ?)",
        )
        .bind(&id)
        .bind(now() - SENDING_FOR)
        .execute(&mut *tx)
        .await?;
        if gone.rows_affected() == 0 {
            // It is being sent (#45): its file is on its way to a printer.
            return Ok(Some(Err(())));
        }
        if print.expired_at.is_none() {
            let whose = if print.owner.id == me.id {
                "their".to_owned()
            } else {
                format!("{}'s", print.owner.name)
            };
            audit::record(
                &mut tx,
                &Actor::user(me.id, &me.name),
                Event {
                    kind: AuditKind::PrintDeleted,
                    printer: None,
                    subject: Some((print.owner.id, &print.owner.name)),
                    summary: format!("{} deleted {whose} print {:?}", me.name, print.filename),
                },
            )
            .await?;
        }
        tx.commit().await?;
        Ok::<_, sqlx::Error>(Some(Ok(print)))
    }
    .await;
    match done {
        Ok(Some(Err(()))) => error(
            StatusCode::CONFLICT,
            "that print is being sent to a printer right now",
        ),
        Ok(Some(Ok(print))) => {
            // After the commit: a file left behind by a failure here wastes
            // space; a row left pointing at no file would be a print that
            // cannot be sent.
            remove_files(&files_dir, &print.id, &print.plates).await;
            StatusCode::NO_CONTENT.into_response()
        }
        Ok(None) => not_found(),
        Err(e) => error(StatusCode::SERVICE_UNAVAILABLE, e.to_string()),
    }
}

// ---- expiry -----------------------------------------------------------------

/// Expire every print still waiting at `at` past its time: delete its files,
/// and keep its row as the notice its owner sees. Returns how many.
pub async fn expire(db: &SqlitePool, files_dir: &Path, at: i64) -> Result<usize, sqlx::Error> {
    let due: Vec<Row> = sqlx::query_as(&format!(
        "{SELECT} WHERE p.expired_at IS NULL AND p.expires_at <= ? ORDER BY p.expires_at"
    ))
    .bind(at)
    .fetch_all(db)
    .await?;
    let mut n = 0;
    for print in due.into_iter().map(print_of) {
        let mut tx = db.begin().await?;
        let marked = sqlx::query(
            "UPDATE prints SET expired_at = ? WHERE id = ? AND expired_at IS NULL \
                 AND (sending_at IS NULL OR sending_at < ?)",
        )
        .bind(at)
        .bind(&print.id)
        .bind(at - SENDING_FOR)
        .execute(&mut *tx)
        .await?;
        if marked.rows_affected() == 0 {
            // Deleted, expired or being sent (#45) meanwhile.
            continue;
        }
        audit::record(
            &mut tx,
            &Actor::expiry(),
            Event {
                kind: AuditKind::PrintExpired,
                printer: None,
                subject: Some((print.owner.id, &print.owner.name)),
                summary: format!(
                    "{}'s print {:?} waited unsent past its time and was deleted",
                    print.owner.name, print.filename
                ),
            },
        )
        .await?;
        tx.commit().await?;
        remove_files(files_dir, &print.id, &print.plates).await;
        n += 1;
    }
    Ok(n)
}

/// Expire prints now, and every [`SWEEP_EVERY`] after.
pub fn spawn(db: SqlitePool, files_dir: PathBuf) -> JoinHandle<()> {
    tokio::spawn(async move {
        loop {
            match expire(&db, &files_dir, now()).await {
                Ok(0) => {}
                Ok(n) => tracing::info!(expired = n, "deleted prints that waited unsent too long"),
                Err(e) => tracing::warn!(error = %e, "could not expire waiting prints"),
            }
            tokio::time::sleep(SWEEP_EVERY).await;
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_its_last_part_and_says_what_it_is() {
        assert_eq!(
            named("C:\\Users\\ada\\Benchy.GCODE").unwrap(),
            ("Benchy.GCODE".into(), PrintFormat::Gcode)
        );
        assert_eq!(
            named("/tmp/plate one.gcode.3mf").unwrap(),
            ("plate one.gcode.3mf".into(), PrintFormat::Gcode3mf)
        );
        assert_eq!(
            named(" bed\u{7}.gcode ").unwrap().0,
            "bed.gcode",
            "no control characters"
        );
        for bad in ["model.3mf", "model.stl", "notes.txt", ".gcode", "dir/", ""] {
            assert!(matches!(named(bad), Err(StoreError::Refused(_))), "{bad:?}");
        }
        let long = format!("{}.gcode.3mf", "é".repeat(400));
        let (name, format) = named(&long).unwrap();
        assert_eq!(name.chars().count(), 255);
        assert!(name.ends_with("é.gcode.3mf"), "the ending is kept");
        assert_eq!(format, PrintFormat::Gcode3mf);
    }
}
