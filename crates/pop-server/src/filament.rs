//! Filament from BAM! (#76).
//!
//! Filament lives in BAM!, never in POP: a consumable category weighed in
//! grams, each spool an asset whose stock is its grams, and fields giving
//! its material, color, brand, and who paid for it
//! (docs/integrations/bam.md#filament). POP follows the category and its
//! subcategories live, as it follows the printers, and reads what it shows
//! from what BAM! last said.
//!
//! A spool is an asset counted by quantity in grams. Anything else in the
//! category (a spool holder, a spool weighed in metres) is not filament POP
//! can weigh, and is named as such rather than guessed at.
//!
//! Every screen is sent the stock (#77): each material in each color, its
//! spools added up, with no spool named, so the public stream can carry it.
//! The spools themselves are `GET /api/filament`'s.

use axum::{
    Extension, Json,
    extract::{State, rejection::JsonRejection},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use pop_integrations::{bam::Asset, sync::View};
use tokio::sync::watch;

use crate::{
    AppState,
    api::{
        AddSpool, ApiError, AuditKind, Bought, Filament, FilamentShort, FilamentStock, NewSpool,
        PrinterSpool, ServerEvent, Spool, StockColor, User, Weighed,
    },
    audit::{self, Actor, Event},
    config::FilamentFields,
    events::Events,
    health::{CheckFuture, HealthCheck},
};

/// The filament category as BAM! last said, and how to read its fields.
#[derive(Clone)]
pub struct FilamentSource {
    pub view: watch::Receiver<View>,
    pub fields: FilamentFields,
    /// BAM!, to take from a spool what a print uses (#78). None: nothing
    /// is taken, and every use is owed.
    pub client: Option<pop_integrations::bam::Bam>,
    /// The filament category's BAM! id, where a spool POP adds goes (#259).
    pub category: String,
    /// Whether an admin may add a spool from POP: `[filament] add_spools`.
    pub adding: bool,
}

/// The unit a spool's stock is in.
pub const GRAMS: &str = "g";

/// A field's value, trimmed; none when it is empty or unset.
fn value(a: &Asset, key: &str) -> Option<String> {
    a.field_values
        .get(key)
        .map(|v| v.trim())
        .filter(|v| !v.is_empty())
        .map(str::to_owned)
}

/// Who paid, as the field says it; none for anything else.
fn bought(a: &Asset, key: &str) -> Option<Bought> {
    match value(a, key)?.to_ascii_lowercase().as_str() {
        "space" => Some(Bought::Space),
        "communal" => Some(Bought::Communal),
        _ => None,
    }
}

/// A swatch as the field gives it, when it is a color: `#RRGGBB`, in lower
/// case. Anything else is none, so a screen never draws with what a field
/// happens to hold.
fn swatch(a: &Asset, key: &str) -> Option<String> {
    let v = value(a, key)?;
    let hex = v.strip_prefix('#')?;
    (hex.len() == 6 && hex.bytes().all(|b| b.is_ascii_hexdigit()))
        .then(|| format!("#{}", hex.to_ascii_lowercase()))
}

/// What the spool weighs empty, as the field gives it: whole grams, with or
/// without a "g" after them ("250", "250 g"). Anything else is none.
fn tare(a: &Asset, key: &str) -> Option<i64> {
    let v = value(a, key)?;
    let n = v.strip_suffix('g').unwrap_or(&v).trim();
    n.parse::<i64>().ok().filter(|g| (0..=10_000).contains(g))
}

/// The asset as a spool, when it is one: counted by quantity, in grams.
pub fn spool(a: &Asset, fields: &FilamentFields) -> Option<Spool> {
    let stock = a.asset.stock.as_ref().filter(|s| s.unit == GRAMS)?;
    Some(Spool {
        id: a.asset.id.clone(),
        name: a.asset.name.clone(),
        material: value(a, &fields.material),
        color: value(a, &fields.color),
        brand: value(a, &fields.brand),
        bought: bought(a, &fields.bought),
        swatch: swatch(a, &fields.swatch),
        tare: tare(a, &fields.tare),
        grams: stock.quantity,
        running_low: stock.is_running_low,
    })
}

/// What POP shows of the filament category, from what BAM! last said.
pub fn filament(view: &View, fields: &FilamentFields) -> Filament {
    let mut spools = Vec::new();
    let mut unweighed = Vec::new();
    for a in &view.assets {
        match spool(a, fields) {
            Some(s) => spools.push(s),
            None => unweighed.push(a.asset.name.clone()),
        }
    }
    // Lower case first, so "pla" and "PLA" sort together; then as written,
    // so the order is the same every time.
    let fold = |s: &Option<String>| s.as_deref().map(str::to_lowercase);
    spools.sort_by(|a, b| {
        (fold(&a.material), fold(&a.color), &a.name, &a.id).cmp(&(
            fold(&b.material),
            fold(&b.color),
            &b.name,
            &b.id,
        ))
    });
    unweighed.sort();
    Filament {
        spools,
        unweighed,
        live: view.live,
        error: view.error.clone(),
        adding: false,
    }
}

/// The stock every screen is sent: the spools by material and color, added
/// up. Material and color are matched without regard to case or the space
/// around them, and shown as the first spool (in [`filament`]'s order) has
/// them.
pub fn stock(f: &Filament) -> FilamentStock {
    let key = |s: &Spool| {
        (
            s.material.as_deref().map(|m| m.trim().to_lowercase()),
            s.color.as_deref().map(|c| c.trim().to_lowercase()),
        )
    };
    let mut colors: Vec<(_, StockColor)> = Vec::new();
    for s in &f.spools {
        let k = key(s);
        match colors.iter_mut().find(|(c, _)| *c == k) {
            Some((_, c)) => {
                c.grams += s.grams;
                c.spools += 1;
                c.running_low |= s.running_low;
                c.swatch = c.swatch.take().or_else(|| s.swatch.clone());
                if c.bought != s.bought {
                    c.bought = None;
                }
            }
            None => colors.push((
                k,
                StockColor {
                    material: s.material.clone(),
                    color: s.color.clone(),
                    swatch: s.swatch.clone(),
                    grams: s.grams,
                    spools: 1,
                    running_low: s.running_low,
                    bought: s.bought,
                },
            )),
        }
    }
    FilamentStock {
        colors: colors.into_iter().map(|(_, c)| c).collect(),
        live: f.live,
    }
}

impl FilamentSource {
    /// The stock, as BAM! last said.
    pub fn stock(&self) -> FilamentStock {
        stock(&filament(&self.view.borrow(), &self.fields))
    }
}

/// Tell every screen when the stock changes (#77), until aborted. The first
/// read is sent too, once it differs from nothing.
pub fn spawn_publisher(source: FilamentSource, events: Events) -> tokio::task::JoinHandle<()> {
    let mut view = source.view.clone();
    tokio::spawn(async move {
        let mut last = None;
        loop {
            let now = source.stock();
            if last.as_ref() != Some(&now) {
                events.publish(ServerEvent::Filament(now.clone()));
                last = Some(now);
            }
            if view.changed().await.is_err() {
                return;
            }
        }
    })
}

// ---- using filament when a print is sent (#78) -------------------------------

/// Why a send can't go with the spool it named: a status and words for the
/// member, and the shortfall when that is why.
#[derive(Debug)]
pub struct SpoolRefused {
    pub code: StatusCode,
    pub words: String,
    pub short: Option<FilamentShort>,
}

fn refused(code: StatusCode, words: impl Into<String>) -> SpoolRefused {
    SpoolRefused {
        code,
        words: words.into(),
        short: None,
    }
}

/// The spool a send is from, when POP reads filament: the one it names,
/// which must be on the shelf and of the print's material. One must be
/// named when the print says what it uses; otherwise naming one is still
/// how POP remembers it (None: no filament read, or none named).
pub fn spool_for_send(
    source: Option<&FilamentSource>,
    named: Option<&str>,
    printer: &str,
    needs: &[(Option<String>, i64)],
) -> Result<Option<Spool>, SpoolRefused> {
    let Some(source) = source else {
        return Ok(None);
    };
    let Some(id) = named else {
        return if needs.is_empty() {
            Ok(None)
        } else {
            Err(refused(
                StatusCode::CONFLICT,
                format!(
                    "Say which spool is on the {printer}, so POP can take what the print uses."
                ),
            ))
        };
    };
    let shelf = filament(&source.view.borrow(), &source.fields);
    let Some(spool) = shelf.spools.into_iter().find(|s| s.id == id) else {
        return Err(refused(
            StatusCode::NOT_FOUND,
            "There's no such spool on the shelf.",
        ));
    };
    if let Some(m) = &spool.material {
        let other: Vec<&str> = needs
            .iter()
            .filter_map(|(n, _)| n.as_deref())
            .filter(|n| !n.eq_ignore_ascii_case(m))
            .collect();
        if let Some(n) = other.first() {
            return Err(refused(
                StatusCode::CONFLICT,
                format!("That spool is {m}, and this print is sliced for {n}."),
            ));
        }
    }
    Ok(Some(spool))
}

/// What a send took from its spool.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Taken {
    /// BAM! took these grams.
    Took(i64),
    /// BAM! couldn't be asked: these grams are owed, and taken later.
    Owed(i64),
}

impl Taken {
    pub fn grams(self) -> i64 {
        match self {
            Self::Took(g) | Self::Owed(g) => g,
        }
    }
}

/// Take `grams` from `spool` in BAM!, before the printer is told: under
/// BAM!'s inventory lock, so two prints sent at once can't both take its
/// last. Too little on it refuses the send, saying how much is left. A BAM!
/// that can't be asked doesn't stop the print: the use is owed.
pub async fn take(
    source: &FilamentSource,
    spool: &Spool,
    grams: i64,
) -> Result<Taken, SpoolRefused> {
    if grams <= 0 {
        return Ok(Taken::Took(0));
    }
    let Some(bam) = &source.client else {
        return Ok(Taken::Owed(grams));
    };
    match bam.use_up(&spool.id, grams).await {
        Ok(_) => Ok(Taken::Took(grams)),
        Err(e @ pop_integrations::bam::BamError::NotEnough(_)) => {
            let left = e.left().unwrap_or(spool.grams);
            Err(SpoolRefused {
                code: StatusCode::CONFLICT,
                words: format!(
                    "The print needs about {}, and the spool has {} left.",
                    crate::checks::weight(grams),
                    crate::checks::weight(left)
                ),
                short: Some(FilamentShort {
                    spool: spool.id.clone(),
                    material: spool.material.clone(),
                    color: spool.color.clone(),
                    needed: grams,
                    left,
                }),
            })
        }
        Err(e) => {
            tracing::warn!(
                "{} g of {:?} is owed to BAM!, to take once it can: {e}",
                grams,
                spool.name
            );
            Ok(Taken::Owed(grams))
        }
    }
}

/// Give back what a send took, when its printer never started it.
pub async fn give_back(source: &FilamentSource, spool: &Spool, taken: Taken) {
    let (Taken::Took(g), Some(bam)) = (taken, &source.client) else {
        return;
    };
    if g == 0 {
        return;
    }
    if let Err(e) = bam.give_back(&spool.id, g).await {
        tracing::error!(
            "the printer never started a print, but {g} g couldn't be given back to {:?} in BAM!: {e}",
            spool.name
        );
    }
}

/// Take what is owed (#78): each send's grams BAM! couldn't be asked for,
/// oldest first. Too little left on a spool takes what is left. Run every
/// `every`, until aborted.
pub fn spawn_owed(
    source: FilamentSource,
    db: sqlx::SqlitePool,
    every: std::time::Duration,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        loop {
            if let Err(e) = take_owed(&source, &db).await {
                tracing::warn!("couldn't take owed filament: {e}");
            }
            tokio::time::sleep(every).await;
        }
    })
}

/// Take every use that is owed, once; how many were taken.
pub async fn take_owed(
    source: &FilamentSource,
    db: &sqlx::SqlitePool,
) -> Result<usize, sqlx::Error> {
    let Some(bam) = &source.client else {
        return Ok(0);
    };
    let owed: Vec<(i64, String, i64)> =
        sqlx::query_as("SELECT id, spool, spool_grams FROM sends WHERE spool_owed = 1 ORDER BY id")
            .fetch_all(db)
            .await?;
    let mut done = 0;
    for (id, spool, grams) in owed {
        let took = match bam.use_up(&spool, grams).await {
            Ok(_) => true,
            Err(e @ pop_integrations::bam::BamError::NotEnough(_)) => {
                // Printed already: what is left was used.
                tracing::warn!(
                    "owed {grams} g of spool {spool}, which has less: {e}; it's now empty"
                );
                bam.set_quantity(&spool, 0).await.is_ok()
            }
            Err(e) => {
                tracing::warn!("still owe {grams} g of spool {spool}: {e}");
                false
            }
        };
        if took {
            sqlx::query("UPDATE sends SET spool_owed = 0 WHERE id = ?")
                .bind(id)
                .execute(db)
                .await?;
            done += 1;
        }
    }
    Ok(done)
}

/// Remember `spool` as on `printer`, as of `at`.
pub async fn remember(
    tx: &mut sqlx::SqliteConnection,
    printer: &str,
    spool: &str,
    at: i64,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO printer_spools (printer, spool, at) VALUES (?, ?, ?) \
         ON CONFLICT (printer) DO UPDATE SET spool = excluded.spool, at = excluded.at",
    )
    .bind(printer)
    .bind(spool)
    .bind(at)
    .execute(tx)
    .await?;
    Ok(())
}

/// `GET /api/printers/{bam_id}/spool`: the spool on a printer (#78), as the
/// last print sent there said.
pub async fn on_printer(
    State(state): State<AppState>,
    axum::extract::Path(printer): axum::extract::Path<String>,
) -> Response {
    let spool: Result<Option<String>, _> =
        sqlx::query_scalar("SELECT spool FROM printer_spools WHERE printer = ?")
            .bind(&printer)
            .fetch_optional(&state.db)
            .await;
    match spool {
        Ok(spool) => Json(PrinterSpool { spool }).into_response(),
        Err(e) => (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(ApiError {
                error: e.to_string(),
            }),
        )
            .into_response(),
    }
}

// ---- weighing a spool back in (#79) --------------------------------------------

/// The most a scale is taken to say: more is a slip of the finger.
pub const MOST_GRAMS: i64 = 100_000;

fn said(code: StatusCode, words: impl Into<String>) -> Response {
    (
        code,
        Json(ApiError {
            error: words.into(),
        }),
    )
        .into_response()
}

/// `POST /api/filament/{spool}/weigh` (#79): a spool going back on the
/// shelf, weighed. BAM! is told what is on it (`{"set": n}`), correcting the
/// difference between slicers' estimates and what prints used; it is off
/// any printer it was on; and it is recorded.
pub async fn weigh(
    State(state): State<AppState>,
    axum::Extension(me): axum::Extension<User>,
    axum::extract::Path(id): axum::extract::Path<String>,
    body: Result<Json<Weighed>, axum::extract::rejection::JsonRejection>,
) -> Response {
    let Json(w) = match body {
        Ok(b) => b,
        Err(e) => return said(StatusCode::BAD_REQUEST, e.body_text()),
    };
    let Some(source) = &state.filament else {
        return said(
            StatusCode::NOT_FOUND,
            "POP reads no filament: an admin sets [filament] (docs/integrations/bam.md#filament)",
        );
    };
    let shelf = filament(&source.view.borrow(), &source.fields);
    let Some(spool) = shelf.spools.into_iter().find(|s| s.id == id) else {
        return said(StatusCode::NOT_FOUND, "There's no such spool on the shelf.");
    };
    if !(0..=MOST_GRAMS).contains(&w.grams) {
        return said(
            StatusCode::BAD_REQUEST,
            format!("A spool weighs from 0 to {MOST_GRAMS} g."),
        );
    }
    let grams = if w.with_spool {
        let Some(tare) = spool.tare else {
            return said(
                StatusCode::CONFLICT,
                "BAM! doesn't say what this spool weighs empty. Weigh the filament alone, or put the empty spool's weight in BAM!.",
            );
        };
        if w.grams < tare {
            return said(
                StatusCode::BAD_REQUEST,
                format!(
                    "That's less than the empty spool weighs ({}).",
                    crate::checks::weight(tare)
                ),
            );
        }
        w.grams - tare
    } else {
        w.grams
    };
    let Some(bam) = &source.client else {
        return said(StatusCode::SERVICE_UNAVAILABLE, "POP can't reach BAM!.");
    };
    let asset = match bam.set_quantity(&spool.id, grams).await {
        Ok(a) => a,
        Err(e) => {
            return said(
                StatusCode::BAD_GATEWAY,
                format!("BAM! wasn't told, so weigh it again in a moment: {e}"),
            );
        }
    };
    let recorded = async {
        let mut tx = state.db.begin().await?;
        sqlx::query("DELETE FROM printer_spools WHERE spool = ?")
            .bind(&spool.id)
            .execute(&mut *tx)
            .await?;
        audit::record(
            &mut tx,
            &Actor::user(me.id, &me.name),
            Event {
                kind: AuditKind::SpoolWeighed,
                printer: None,
                subject: None,
                summary: format!(
                    "{} weighed {:?} back in: {} (was {})",
                    me.name,
                    spool.name,
                    crate::checks::weight(grams),
                    crate::checks::weight(spool.grams)
                ),
            },
        )
        .await?;
        tx.commit().await
    }
    .await;
    if let Err(e) = recorded {
        // BAM! has it: only POP's record of it is missing.
        tracing::error!(
            "{:?} was weighed in BAM!, but not recorded: {e}",
            spool.name
        );
    }
    match self::spool(&asset, &source.fields) {
        Some(s) => Json(s).into_response(),
        None => said(
            StatusCode::BAD_GATEWAY,
            "BAM! took the weight, but no longer counts this spool in grams.",
        ),
    }
}

/// `/healthz`'s check that POP follows the filament live.
pub struct FilamentLiveHealth(pub watch::Receiver<View>);

impl HealthCheck for FilamentLiveHealth {
    fn name(&self) -> &'static str {
        "bam_filament_live"
    }

    fn check(&self) -> CheckFuture<'_> {
        let live = self.0.borrow().live;
        Box::pin(async move {
            if live {
                Ok(())
            } else {
                Err("BAM!'s live connection for the filament is down: the spools are as BAM! last said".to_owned())
            }
        })
    }
}

/// `GET /api/filament`: the spools, as BAM! last said (#76).
pub async fn list(State(state): State<AppState>) -> Response {
    let Some(source) = &state.filament else {
        return (
            StatusCode::NOT_FOUND,
            Json(ApiError {
                error: "POP reads no filament: an admin sets [filament] (docs/integrations/bam.md#filament)"
                    .into(),
            }),
        )
            .into_response();
    };
    let view = source.view.borrow().clone();
    Json(Filament {
        adding: source.adding,
        ..filament(&view, &source.fields)
    })
    .into_response()
}

/// The most grams a new spool holds: 10 kg.
pub const NEW_MOST_GRAMS: i64 = 10_000;

/// Why a spool was not added (#259): a status and words for the admin.
pub type NotAdded = (StatusCode, String);

/// The category a new spool of `material` goes in: the filament category's
/// own subcategory named for it, as docs/integrations/bam.md keeps one per
/// material, or the filament category itself when there is none.
pub fn category_for(
    root: &str,
    material: &str,
    categories: &[pop_integrations::bam::Category],
) -> String {
    categories
        .iter()
        .find(|c| {
            c.parent_id.as_deref() == Some(root)
                && c.name.trim().eq_ignore_ascii_case(material.trim())
        })
        .map_or_else(|| root.to_owned(), |c| c.id.clone())
}

/// What a new spool's fields say, by the field keys `[filament.fields]`
/// names; a field configured as empty is left out.
pub fn values_for(
    fields: &FilamentFields,
    material: &str,
    color: &str,
    new: &NewSpool,
) -> std::collections::BTreeMap<String, String> {
    let bought = new.bought.map(|b| match b {
        Bought::Space => "space".to_owned(),
        Bought::Communal => "communal".to_owned(),
    });
    let trimmed = |v: &Option<String>| {
        v.as_deref()
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .map(str::to_owned)
    };
    [
        (&fields.material, Some(material.trim().to_owned())),
        (&fields.color, Some(color.trim().to_owned())),
        (&fields.brand, trimmed(&new.brand)),
        (&fields.bought, bought),
        (
            &fields.swatch,
            trimmed(&new.swatch).map(|v| v.to_ascii_lowercase()),
        ),
        (&fields.tare, new.tare.map(|g| g.to_string())),
    ]
    .into_iter()
    .filter(|(key, _)| !key.is_empty())
    .filter_map(|(key, v)| Some((key.clone(), v?)))
    .collect()
}

/// Add a spool of `material` in `color` to BAM!'s filament (#259), as an
/// admin filled it in: in the material's subcategory ([`category_for`]),
/// with its fields and its grams. The spool as BAM! made it. Nothing is
/// recorded here: the caller records it with what it is for.
pub async fn add(
    source: &FilamentSource,
    material: &str,
    color: &str,
    new: &NewSpool,
) -> Result<Spool, NotAdded> {
    let bad = |w: &str| Err((StatusCode::BAD_REQUEST, w.to_owned()));
    if !source.adding {
        return Err((
            StatusCode::CONFLICT,
            "Adding spools from POP is off: an admin gives POP's BAM! token assets.write in the filament's scope, then sets [filament] add_spools (docs/integrations/bam.md#adding-spools). Until then, add it in BAM! and choose it here.".into(),
        ));
    }
    let name = new.name.trim();
    if name.is_empty() || name.chars().count() > 200 {
        return bad("Give the spool a name, up to 200 characters.");
    }
    for (what, v) in [("material", material), ("color", color)] {
        if v.trim().is_empty() || v.trim().chars().count() > 100 {
            return bad(&format!("Give its {what}, up to 100 characters."));
        }
    }
    if !(1..=NEW_MOST_GRAMS).contains(&new.grams) {
        return bad(&format!("A new spool holds from 1 to {NEW_MOST_GRAMS} g."));
    }
    if new.tare.is_some_and(|g| !(0..=NEW_MOST_GRAMS).contains(&g)) {
        return bad(&format!(
            "What it weighs empty is from 0 to {NEW_MOST_GRAMS} g."
        ));
    }
    if let Some(w) = new
        .swatch
        .as_deref()
        .map(str::trim)
        .filter(|w| !w.is_empty())
    {
        let hex = w.strip_prefix('#').unwrap_or("");
        if hex.len() != 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return bad("Give its swatch as #RRGGBB, or leave it empty.");
        }
    }
    let Some(bam) = &source.client else {
        return Err((
            StatusCode::SERVICE_UNAVAILABLE,
            "POP can't reach BAM!.".into(),
        ));
    };
    let told = |e: pop_integrations::bam::BamError| {
        (
            StatusCode::BAD_GATEWAY,
            format!("BAM! didn't add the spool: {e}"),
        )
    };
    let categories = bam.categories().await.map_err(told)?;
    let asset = bam
        .add(&pop_integrations::bam::NewAsset {
            name: name.to_owned(),
            category_ids: vec![category_for(&source.category, material, &categories)],
            field_values: values_for(&source.fields, material, color, new),
            stock: Some(pop_integrations::bam::NewStock {
                quantity: new.grams,
                unit: GRAMS.into(),
                low_stock_threshold: None,
            }),
        })
        .await
        .map_err(told)?;
    spool(&asset, &source.fields).ok_or_else(|| {
        (
            StatusCode::BAD_GATEWAY,
            format!(
                "BAM! added {:?}, but not counted in grams: see to it in BAM!.",
                asset.asset.name
            ),
        )
    })
}

/// `POST /api/admin/filament/spools` (#259): an admin adds a spool that
/// came without a request, such as the space's own black PLA. Recorded.
pub async fn add_spool(
    State(state): State<AppState>,
    Extension(me): Extension<User>,
    body: Result<Json<AddSpool>, JsonRejection>,
) -> Response {
    let refuse = |code: StatusCode, error: String| (code, Json(ApiError { error })).into_response();
    let Json(body) = match body {
        Ok(b) => b,
        Err(e) => return refuse(StatusCode::BAD_REQUEST, e.body_text()),
    };
    let Some(source) = &state.filament else {
        return refuse(
            StatusCode::NOT_FOUND,
            "POP reads no filament: an admin sets [filament] (docs/integrations/bam.md#filament)"
                .into(),
        );
    };
    let s = match add(source, &body.material, &body.color, &body.spool).await {
        Ok(s) => s,
        Err((code, words)) => return refuse(code, words),
    };
    let recorded: Result<(), sqlx::Error> = async {
        let mut tx = state.db.begin().await?;
        audit::record(
            &mut tx,
            &Actor::user(me.id, &me.name),
            Event {
                kind: AuditKind::SpoolAdded,
                printer: None,
                subject: None,
                summary: added_summary(&me.name, &s),
            },
        )
        .await?;
        tx.commit().await
    }
    .await;
    if let Err(e) = recorded {
        // BAM! has it, so it is on the shelf: say so, and that the log
        // missed it.
        tracing::error!("spool {} added to BAM!, but not recorded: {e}", s.id);
    }
    (StatusCode::CREATED, Json(s)).into_response()
}

/// The audit log's words for a spool added (#259).
pub fn added_summary(by: &str, s: &Spool) -> String {
    format!(
        "{by} added {:?} to BAM!, {} g of {} {}",
        s.name,
        s.grams,
        s.color.as_deref().unwrap_or("?"),
        s.material.as_deref().unwrap_or("?")
    )
}
