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
    Json,
    extract::State,
    http::StatusCode,
    response::{IntoResponse, Response},
};
use pop_integrations::{bam::Asset, sync::View};
use tokio::sync::watch;

use crate::{
    AppState,
    api::{ApiError, Bought, Filament, FilamentStock, ServerEvent, Spool, StockColor},
    config::FilamentFields,
    events::Events,
    health::{CheckFuture, HealthCheck},
};

/// The filament category as BAM! last said, and how to read its fields.
#[derive(Clone)]
pub struct FilamentSource {
    pub view: watch::Receiver<View>,
    pub fields: FilamentFields,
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
    Json(filament(&view, &source.fields)).into_response()
}
