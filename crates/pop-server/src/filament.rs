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
    api::{ApiError, Bought, Filament, Spool},
    config::FilamentFields,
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
