//! The slicer's upload (#37): `POST /api/files/local`, as OctoPrint answers
//! it, so the tower can be added as a physical printer in PrusaSlicer,
//! SuperSlicer and OrcaSlicer. The slicer's personal API key (#13), in
//! `X-Api-Key`, says whose print it is.
//!
//! The request is a multipart form: the file as `file`, with `print`
//! ("true" for "Upload and print"), `path`, and from OrcaSlicer, for a
//! `.gcode.3mf`, `plateindex`. Upload and print is taken as upload: the print
//! waits for its owner to tap in at the tower (#45). `path` names an
//! OctoPrint folder, which POP has none of, and is ignored.
//!
//! The file streams to `uploads/` under the data directory, beside the files
//! directory so a half-arrived upload is never in a backup, and is refused as
//! soon as it passes `[prints].max_file_mb`. Then it is stored as any print
//! is (crate::prints).
//!
//! A refusal is plain text, the reason alone. Each slicer shows a refusal's
//! body to the member, and Cura's plugin shows it only when it is
//! `text/plain` ("OctoPrint responded with an unknown error" otherwise).
//!
//! # Cura
//!
//! Cura reaches OctoPrint through a third-party plugin (fieldOfView's
//! OctoPrint Connection, read at v3.7.3), which wants more than the upload:
//!
//! - **Adding the printer**, it takes a key as good only when
//!   `GET /api/settings` answers 200 (`DiscoverOctoPrintAction.py`).
//! - **Connected**, it polls `GET /api/printer` and `GET /api/job`, and
//!   counts itself connected only on a 200 or a 409 from the first. POP
//!   answers 409, OctoPrint's own answer for no printer connected, which is
//!   true of the tower: a print waits for its owner, so Cura shows it
//!   offline, and its "Queue job" uploads.
//! - **After a queued upload**, it cuts the end point from the `Location` the
//!   upload answered with and sends `{"command": "select"}` there, which POP
//!   takes and does nothing with: the print is waiting already. Qt drops a
//!   `Location` with no scheme, and the plugin then fails in its upload's
//!   reply, so it is absolute ([`location`]).
//!
//! `/api/printerprofiles`, `/api/login` and the appkeys plugin it asks for
//! too, it does without: their 404 is a warning in its log, not a refusal.
//! Any other refusal it shows as an error, so nothing above answers one it
//! has no need to.

use std::{
    net::SocketAddr,
    path::{Path, PathBuf},
};

use axum::{
    Extension, Json,
    extract::{ConnectInfo, Multipart, Path as UrlPath, State},
    http::{HeaderMap, StatusCode, header, uri::Authority},
    response::{IntoResponse, Response},
};
use serde::Deserialize;
use tokio::io::AsyncWriteExt;

use crate::{
    AppState, access,
    api::User,
    config::Access,
    prints::{self, StoreError},
};

/// Where uploads arrive, under the data directory.
pub const UPLOADS_DIR: &str = "uploads";
/// The most a form field other than the file may hold.
const FIELD_BYTES: usize = 1024;
/// The most fields a form may have: a slicer sends four or five.
const FIELDS: usize = 32;

/// A refusal, as the slicer shows it: the reason, in plain text.
fn error(code: StatusCode, msg: impl Into<String>) -> Response {
    (
        code,
        [(header::CONTENT_TYPE, "text/plain; charset=utf-8")],
        msg.into(),
    )
        .into_response()
}

/// An upload being written, deleted unless it is kept.
struct Arriving(Option<PathBuf>);

impl Drop for Arriving {
    fn drop(&mut self) {
        if let Some(p) = self.0.take() {
            let _ = std::fs::remove_file(p);
        }
    }
}

/// `POST /api/files/local`.
pub async fn upload(
    State(state): State<AppState>,
    Extension(me): Extension<User>,
    connect: Option<Extension<ConnectInfo<SocketAddr>>>,
    headers: HeaderMap,
    mut form: Multipart,
) -> Response {
    let peer = connect.map(|Extension(ConnectInfo(a))| a.ip());
    let Some(files_dir) = state.files_dir.clone() else {
        return error(StatusCode::SERVICE_UNAVAILABLE, "this POP keeps no files");
    };
    let limit = state.prints.max_file_bytes();
    let dir = files_dir
        .parent()
        .map_or_else(|| PathBuf::from(UPLOADS_DIR), |d| d.join(UPLOADS_DIR));
    let mut file: Option<(String, Arriving)> = None;
    let mut fields = 0;
    loop {
        let field = match form.next_field().await {
            Ok(Some(f)) => f,
            Ok(None) => break,
            Err(e) => {
                return error(
                    StatusCode::BAD_REQUEST,
                    format!("the upload is not a form POP reads: {e}"),
                );
            }
        };
        fields += 1;
        if fields > FIELDS {
            return error(StatusCode::BAD_REQUEST, "the upload has too many fields");
        }
        if field.name() == Some("file") {
            if file.is_some() {
                return error(StatusCode::BAD_REQUEST, "send one file at a time");
            }
            let name = field.file_name().unwrap_or_default().to_owned();
            match receive(field, &dir, limit).await {
                Ok(arriving) => file = Some((name, arriving)),
                Err((code, why)) => return error(code, why),
            }
        } else {
            // print, select, path, plateindex and anything else: read, so
            // the form is read to its end, and bounded.
            let mut field = field;
            let mut n = 0;
            loop {
                match field.chunk().await {
                    Ok(Some(c)) => {
                        n += c.len();
                        if n > FIELD_BYTES {
                            return error(StatusCode::BAD_REQUEST, "a form field is too long");
                        }
                    }
                    Ok(None) => break,
                    Err(e) => {
                        return error(
                            StatusCode::BAD_REQUEST,
                            format!("the upload is not a form POP reads: {e}"),
                        );
                    }
                }
            }
        }
    }
    let Some((name, arriving)) = file else {
        return error(StatusCode::BAD_REQUEST, "the upload has no file in it");
    };
    let path = arriving.0.clone().expect("an arriving upload has its path");
    match prints::store(&state.db, &files_dir, &state.prints, &me, &name, &path).await {
        // Stored, the upload was moved into place, so dropping `arriving`
        // finds nothing to delete; refused, it deletes it.
        Ok(print) => {
            drop(arriving);
            let mut res = (
                StatusCode::CREATED,
                Json(serde_json::json!({
                    "done": true,
                    "files": {"local": {"name": print.filename, "origin": "local"}},
                    // It waits for its owner at the tower, whatever was asked.
                    "effectiveSelect": false,
                    "effectivePrint": false,
                })),
            )
                .into_response();
            // Where Cura's plugin sends its select ([`select`]).
            if let Some(l) =
                location(&state.access, peer, &headers, &print.id).and_then(|l| l.parse().ok())
            {
                res.headers_mut().insert(header::LOCATION, l);
            }
            res
        }
        Err(StoreError::Refused(why)) => error(StatusCode::BAD_REQUEST, why),
        Err(StoreError::Full(why)) => error(StatusCode::CONFLICT, why),
        Err(e) => error(StatusCode::SERVICE_UNAVAILABLE, e.to_string()),
    }
}

/// The print `id`'s address, as the client reached POP, for the upload's
/// `Location`: absolute, since Qt takes no other. HTTP, as POP serves,
/// unless a trusted proxy says it was reached over HTTPS. None with no
/// `Host`, or one that is not an address alone.
fn location(
    access: &Access,
    peer: Option<std::net::IpAddr>,
    headers: &HeaderMap,
    id: &str,
) -> Option<String> {
    let host: Authority = headers.get(header::HOST)?.to_str().ok()?.parse().ok()?;
    if host.as_str().contains('@') {
        return None;
    }
    let https = access::is_trusted_proxy(access, peer)
        && headers
            .get("x-forwarded-proto")
            .is_some_and(|v| v.as_bytes().eq_ignore_ascii_case(b"https"));
    let scheme = if https { "https" } else { "http" };
    Some(format!("{scheme}://{host}/api/files/local/{id}"))
}

/// Write the file field to `dir`, refusing it one byte past `limit`.
async fn receive(
    mut field: axum::extract::multipart::Field<'_>,
    dir: &Path,
    limit: u64,
) -> Result<Arriving, (StatusCode, String)> {
    let unavailable = |e: std::io::Error| {
        (
            StatusCode::SERVICE_UNAVAILABLE,
            format!("the upload could not be kept: {e}"),
        )
    };
    tokio::fs::create_dir_all(dir).await.map_err(unavailable)?;
    let path = dir.join(format!("{}.part", hex::encode(rand::random::<[u8; 16]>())));
    let arriving = Arriving(Some(path.clone()));
    let mut out = tokio::fs::File::create(&path).await.map_err(unavailable)?;
    let mut n: u64 = 0;
    loop {
        match field.chunk().await {
            Ok(Some(c)) => {
                n += c.len() as u64;
                if n > limit {
                    return Err((
                        StatusCode::PAYLOAD_TOO_LARGE,
                        format!("a print may be at most {} MB", limit / 1024 / 1024),
                    ));
                }
                out.write_all(&c).await.map_err(unavailable)?;
            }
            Ok(None) => break,
            Err(e) => {
                return Err((
                    StatusCode::BAD_REQUEST,
                    format!("the upload did not arrive whole: {e}"),
                ));
            }
        }
    }
    out.flush().await.map_err(unavailable)?;
    Ok(arriving)
}

/// `GET /api/settings`: what Cura's plugin asks to learn the key is good.
/// It reads features (an SD card, a webcam, OctoPrint plugins) from what it
/// gets, and POP claims none.
pub async fn settings() -> Response {
    Json(serde_json::json!({})).into_response()
}

/// `GET /api/printer`: no printer connected, as OctoPrint says it. The tower
/// starts a print only for its owner, at the tower.
pub async fn printer() -> Response {
    error(StatusCode::CONFLICT, "Printer is not operational")
}

/// `GET /api/job`: no job, as OctoPrint answers with no printer connected.
/// Cura's plugin reads `job.file.name` and each of `progress`'s fields, and
/// fails on a reply without them.
pub async fn job() -> Response {
    Json(serde_json::json!({
        "job": {
            "file": {"name": null, "path": null, "size": null, "origin": null, "date": null},
            "estimatedPrintTime": null,
            "filament": null,
        },
        "progress": {"completion": null, "filepos": null, "printTime": null, "printTimeLeft": null},
        "state": "Offline",
    }))
    .into_response()
}

/// What Cura's plugin sends to an uploaded file.
#[derive(Deserialize)]
pub struct FileCommand {
    command: String,
    #[serde(default)]
    print: bool,
}

/// `POST /api/files/local/{id}`, `{"command": "select"}`: taken, and nothing
/// done, since the print waits for its owner already. Only its owner's key
/// reaches it, and only while it waits. To start it is refused: that is done
/// at the tower.
pub async fn select(
    State(state): State<AppState>,
    Extension(me): Extension<User>,
    UrlPath(id): UrlPath<String>,
    Json(cmd): Json<FileCommand>,
) -> Response {
    let waiting: Result<Option<i64>, sqlx::Error> = sqlx::query_scalar(
        "SELECT 1 FROM prints WHERE id = ? AND user_id = ? AND expired_at IS NULL",
    )
    .bind(&id)
    .bind(me.id)
    .fetch_optional(&state.db)
    .await;
    match waiting {
        Ok(Some(_)) => {}
        Ok(None) => return error(StatusCode::NOT_FOUND, "you have no such print waiting"),
        Err(e) => return error(StatusCode::SERVICE_UNAVAILABLE, e.to_string()),
    }
    if cmd.command != "select" {
        return error(
            StatusCode::BAD_REQUEST,
            format!("POP does not {:?} a print", cmd.command),
        );
    }
    if cmd.print {
        return error(
            StatusCode::CONFLICT,
            "the print is waiting for you: tap in at the tower to start it",
        );
    }
    StatusCode::NO_CONTENT.into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn headers(h: &[(&str, &str)]) -> HeaderMap {
        let mut m = HeaderMap::new();
        for (k, v) in h {
            m.insert(
                axum::http::HeaderName::from_bytes(k.as_bytes()).unwrap(),
                v.parse().unwrap(),
            );
        }
        m
    }

    #[test]
    fn a_location_is_where_the_client_reached_pop() {
        let access = Access {
            trusted_proxies: vec!["127.0.0.1/32".parse().unwrap()],
            ..Access::default()
        };
        let lan = Some("192.168.1.40".parse().unwrap());
        let proxy = Some("127.0.0.1".parse().unwrap());
        let at = |peer, h: &[(&str, &str)]| location(&access, peer, &headers(h), "abc");
        assert_eq!(
            at(lan, &[("host", "pop.local:8080")]).as_deref(),
            Some("http://pop.local:8080/api/files/local/abc")
        );
        // HTTPS on a trusted proxy's word, and only on it.
        let tls = [("host", "pop.example.org"), ("x-forwarded-proto", "https")];
        assert_eq!(
            at(proxy, &tls).as_deref(),
            Some("https://pop.example.org/api/files/local/abc")
        );
        assert_eq!(
            at(lan, &tls).as_deref(),
            Some("http://pop.example.org/api/files/local/abc")
        );
        // No address to give.
        assert_eq!(at(lan, &[]), None);
        assert_eq!(at(lan, &[("host", "a b")]), None);
        assert_eq!(at(lan, &[("host", "user@evil.example")]), None);
        assert_eq!(at(lan, &[("host", "pop.local/x")]), None);
    }
}
