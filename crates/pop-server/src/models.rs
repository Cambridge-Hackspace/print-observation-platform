//! Which printers can run a file (#24), by the printer model its slicer
//! wrote into it (pop_gcode) and the model BAM! gives each printer on the
//! tower.
//!
//! Slicers name the same printer differently: PrusaSlicer writes "MK4S",
//! SuperSlicer "ENDER3V2", OrcaSlicer "Creality Ender-3 V2", Bambu Studio
//! "Bambu Lab A1 mini", Cura "Creality Ender-3". So two models are compared
//! as [`canonical`] writes them: letters and digits only, in lower case,
//! with a maker's name in front taken off. That makes "Creality Ender-3 V2",
//! "ENDER3V2" and "Ender-3 V2" one model, and keeps "Ender-3" and
//! "Ender-3 V2", or "MK4" and "MK4S", two.
//!
//! What that does not join, an admin can: an alias says a file sliced for
//! one model runs on printers of another (`model_aliases`). The desk lists
//! the models waiting prints name that no printer fits, to say which are
//! wanted.
//!
//! This says only how a file fits; what is allowed is the checks' to say
//! (#43, #44), including what to do with a file that names no model.

use std::collections::BTreeMap;

use axum::{
    Extension, Json,
    extract::{Path, State, rejection::JsonRejection},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use sqlx::SqlitePool;

use crate::{
    AppState,
    api::{
        ApiError, AuditKind, ModelAlias, ModelFit, NewModelAlias, PlateFit, PrintPlate,
        PrintPrinter, PrinterModels, TowerState, UnmatchedModel, User,
    },
    audit::{self, Actor, Event},
    users::now,
};

/// Makers whose name a slicer may or may not put in front of a model, the
/// longer of two that start alike first. Taken off only when something is
/// left, so a model that is only a maker's name stays itself.
const MAKERS: &[&str] = &[
    "bambulab",
    "bambu",
    "creality",
    "originalprusa",
    "prusaresearch",
    "prusa",
    "ultimaker",
    "anycubic",
    "elegoo",
    "sovol",
    "qidi",
    "flashforge",
    "artillery",
    "biqu",
    "ankermake",
    "anker",
    "snapmaker",
    "raise3d",
    "lulzbot",
];

/// A print's name as people say it: "gear_housing" from
/// "gear_housing.gcode", as the tower's screens do (web: tower/need.ts).
pub fn print_name(file: &str) -> &str {
    let lower = file.to_ascii_lowercase();
    for ending in [".gcode.3mf", ".bgcode", ".gcode", ".gco", ".3mf", ".g"] {
        if lower.ends_with(ending) && file.len() > ending.len() {
            return &file[..file.len() - ending.len()];
        }
    }
    file
}

/// The most characters a model may have in an alias.
const MODEL_CHARS: usize = 128;

/// `model` as it is compared: letters and digits only, lower case, its
/// maker's name off the front.
pub fn canonical(model: &str) -> String {
    let s: String = model
        .chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect();
    match MAKERS.iter().find_map(|m| s.strip_prefix(m)) {
        Some(rest) if !rest.is_empty() => rest.to_owned(),
        _ => s,
    }
}

/// How a plate sliced for `file` fits a printer of model `printer`, with
/// `aliases` as canonical (file, printer) pairs.
pub fn fit(file: Option<&str>, printer: Option<&str>, aliases: &[(String, String)]) -> ModelFit {
    let file = file.map(canonical).filter(|f| !f.is_empty());
    let printer = printer.map(canonical).filter(|p| !p.is_empty());
    let Some(file) = file else {
        return ModelFit::FileSaysNone;
    };
    let Some(printer) = printer else {
        return ModelFit::PrinterSaysNone;
    };
    if file == printer {
        ModelFit::Same
    } else if aliases.iter().any(|(f, p)| *f == file && *p == printer) {
        ModelFit::Alias
    } else {
        ModelFit::Other
    }
}

/// A printer on the tower, as matching needs it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TowerModel {
    pub id: String,
    pub name: String,
    pub model: Option<String>,
}

/// The printers on the tower, from BAM!'s view, with their models.
pub async fn on_tower(state: &AppState) -> Result<Vec<TowerModel>, sqlx::Error> {
    let Some(view) = state.bam_view.as_ref() else {
        return Ok(Vec::new());
    };
    let assets = view.borrow().printers.clone();
    let decided = crate::tower::states(&state.db).await?;
    let key = state
        .bam
        .as_ref()
        .map_or_else(|| "model".to_owned(), |b| b.fields.model.clone());
    Ok(assets
        .into_iter()
        .filter(|a| decided.get(&a.asset.id) == Some(&TowerState::Added))
        .map(|a| TowerModel {
            model: a
                .field_values
                .get(&key)
                .map(|v| v.trim())
                .filter(|v| !v.is_empty())
                .map(str::to_owned),
            id: a.asset.id,
            name: a.asset.name,
        })
        .collect())
}

type AliasRow = (i64, String, String, i64);

async fn aliases(db: &SqlitePool) -> Result<Vec<ModelAlias>, sqlx::Error> {
    let rows: Vec<AliasRow> = sqlx::query_as(
        "SELECT id, file_model, printer_model, created_at FROM model_aliases \
         ORDER BY canonical_file_model, canonical_printer_model",
    )
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(id, file_model, printer_model, created_at)| ModelAlias {
            id,
            file_model,
            printer_model,
            created_at,
        })
        .collect())
}

/// The aliases as [`fit`] takes them.
pub async fn canonical_aliases(db: &SqlitePool) -> Result<Vec<(String, String)>, sqlx::Error> {
    sqlx::query_as("SELECT canonical_file_model, canonical_printer_model FROM model_aliases")
        .fetch_all(db)
        .await
}

/// How each plate fits each printer, those every plate fits first, then by
/// name.
pub fn printers_for(
    plates: &[PrintPlate],
    printers: &[TowerModel],
    aliases: &[(String, String)],
) -> Vec<PrintPrinter> {
    let mut out: Vec<PrintPrinter> = printers
        .iter()
        .map(|p| {
            let plates: Vec<PlateFit> = plates
                .iter()
                .map(|plate| PlateFit {
                    index: plate.index,
                    fit: fit(plate.printer_model.as_deref(), p.model.as_deref(), aliases),
                })
                .collect();
            PrintPrinter {
                id: p.id.clone(),
                name: p.name.clone(),
                model: p.model.clone(),
                fits: !plates.is_empty() && plates.iter().all(|f| f.fit.fits()),
                plates,
            }
        })
        .collect();
    out.sort_by(|a, b| b.fits.cmp(&a.fits).then_with(|| a.name.cmp(&b.name)));
    out
}

fn error(code: StatusCode, msg: impl Into<String>) -> Response {
    (code, Json(ApiError { error: msg.into() })).into_response()
}

/// `GET /api/prints/{id}/printers`: which printers on the tower the print
/// was sliced for, for its owner, or an admin.
pub async fn for_print(
    State(state): State<AppState>,
    Extension(me): Extension<User>,
    Path(id): Path<String>,
) -> Response {
    let done = async {
        let Some(print) = crate::prints::visible(&state.db, &me, &id).await? else {
            return Ok(None);
        };
        let printers = on_tower(&state).await?;
        let aliases = canonical_aliases(&state.db).await?;
        Ok::<_, sqlx::Error>(Some(printers_for(&print.plates, &printers, &aliases)))
    }
    .await;
    match done {
        Ok(Some(list)) => Json(list).into_response(),
        Ok(None) => error(StatusCode::NOT_FOUND, "you have no such print"),
        Err(e) => error(StatusCode::SERVICE_UNAVAILABLE, e.to_string()),
    }
}

/// `GET /api/admin/models`: the aliases, the tower's printers' models, and
/// what waiting prints were sliced for that no printer on the tower fits.
pub async fn list(State(state): State<AppState>) -> Response {
    let done = async {
        let all = aliases(&state.db).await?;
        let canon: Vec<(String, String)> = all
            .iter()
            .map(|a| (canonical(&a.file_model), canonical(&a.printer_model)))
            .collect();
        let printers = on_tower(&state).await?;
        let mut models: Vec<String> = printers.iter().filter_map(|p| p.model.clone()).collect();
        models.sort_by_key(|m| canonical(m));
        models.dedup_by_key(|m| canonical(m));
        let waiting: Vec<(String, String)> =
            sqlx::query_as("SELECT id, plates FROM prints WHERE expired_at IS NULL")
                .fetch_all(&state.db)
                .await?;
        // By canonical model: the first spelling seen, and the prints.
        let mut unmatched: BTreeMap<String, (String, std::collections::BTreeSet<String>)> =
            BTreeMap::new();
        for (id, plates) in waiting {
            let plates: Vec<PrintPlate> = serde_json::from_str(&plates).unwrap_or_default();
            for plate in plates {
                let Some(model) = plate.printer_model else {
                    continue;
                };
                let fits_one = printers
                    .iter()
                    .any(|p| fit(Some(&model), p.model.as_deref(), &canon).fits());
                if !fits_one {
                    unmatched
                        .entry(canonical(&model))
                        .or_insert_with(|| (model.clone(), Default::default()))
                        .1
                        .insert(id.clone());
                }
            }
        }
        Ok::<_, sqlx::Error>(PrinterModels {
            aliases: all,
            printers: models,
            unmatched: unmatched
                .into_values()
                .map(|(file_model, prints)| UnmatchedModel {
                    file_model,
                    prints: prints.len() as i64,
                })
                .collect(),
        })
    }
    .await;
    match done {
        Ok(m) => Json(m).into_response(),
        Err(e) => error(StatusCode::SERVICE_UNAVAILABLE, e.to_string()),
    }
}

fn model_field(name: &str, value: &str) -> Result<String, String> {
    let v = value.trim();
    if v.is_empty()
        || v.chars().count() > MODEL_CHARS
        || v.chars().any(char::is_control)
        || canonical(v).is_empty()
    {
        return Err(format!(
            "{name}: a printer model, with a letter or digit in it, at most {MODEL_CHARS} characters"
        ));
    }
    Ok(v.to_owned())
}

/// `POST /api/admin/model-aliases`: a file sliced for `file_model` runs on
/// printers whose model is `printer_model`.
pub async fn add(
    State(state): State<AppState>,
    Extension(admin): Extension<User>,
    body: Result<Json<NewModelAlias>, JsonRejection>,
) -> Response {
    let Json(body) = match body {
        Ok(b) => b,
        Err(e) => return error(StatusCode::BAD_REQUEST, e.body_text()),
    };
    let (file_model, printer_model) = match (
        model_field("file_model", &body.file_model),
        model_field("printer_model", &body.printer_model),
    ) {
        (Ok(f), Ok(p)) => (f, p),
        (Err(e), _) | (_, Err(e)) => return error(StatusCode::BAD_REQUEST, e),
    };
    if canonical(&file_model) == canonical(&printer_model) {
        return error(
            StatusCode::BAD_REQUEST,
            format!(
                "{file_model:?} and {printer_model:?} are one model already: POP matches them without an alias"
            ),
        );
    }
    let created_at = now();
    let done = async {
        let mut tx = state.db.begin().await?;
        let id: i64 = sqlx::query_scalar(
            "INSERT INTO model_aliases (file_model, printer_model, canonical_file_model, \
             canonical_printer_model, created_at) VALUES (?, ?, ?, ?, ?) RETURNING id",
        )
        .bind(&file_model)
        .bind(&printer_model)
        .bind(canonical(&file_model))
        .bind(canonical(&printer_model))
        .bind(created_at)
        .fetch_one(&mut *tx)
        .await?;
        audit::record(
            &mut tx,
            &Actor::user(admin.id, &admin.name),
            Event {
                kind: AuditKind::ModelAliasAdded,
                printer: None,
                subject: None,
                summary: format!(
                    "{} said a file sliced for {file_model:?} runs on the {printer_model:?}",
                    admin.name
                ),
            },
        )
        .await?;
        tx.commit().await?;
        Ok::<i64, sqlx::Error>(id)
    }
    .await;
    match done {
        Ok(id) => (
            StatusCode::CREATED,
            Json(ModelAlias {
                id,
                file_model,
                printer_model,
                created_at,
            }),
        )
            .into_response(),
        Err(sqlx::Error::Database(e)) if e.is_unique_violation() => error(
            StatusCode::CONFLICT,
            "POP has that alias already, perhaps spelled another way",
        ),
        Err(e) => error(StatusCode::SERVICE_UNAVAILABLE, e.to_string()),
    }
}

/// `DELETE /api/admin/model-aliases/{id}`.
pub async fn remove(
    State(state): State<AppState>,
    Extension(admin): Extension<User>,
    Path(id): Path<i64>,
) -> Response {
    let done = async {
        let mut tx = state.db.begin().await?;
        let gone: Option<(String, String)> = sqlx::query_as(
            "DELETE FROM model_aliases WHERE id = ? RETURNING file_model, printer_model",
        )
        .bind(id)
        .fetch_optional(&mut *tx)
        .await?;
        if let Some((f, p)) = &gone {
            audit::record(
                &mut tx,
                &Actor::user(admin.id, &admin.name),
                Event {
                    kind: AuditKind::ModelAliasRemoved,
                    printer: None,
                    subject: None,
                    summary: format!("{} took away the alias of {f:?} for the {p:?}", admin.name),
                },
            )
            .await?;
        }
        tx.commit().await?;
        Ok::<bool, sqlx::Error>(gone.is_some())
    }
    .await;
    match done {
        Ok(true) => StatusCode::NO_CONTENT.into_response(),
        Ok(false) => error(StatusCode::NOT_FOUND, "there's no such alias"),
        Err(e) => error(StatusCode::SERVICE_UNAVAILABLE, e.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_each_slicer_writes_is_one_model() {
        // As the fixtures in crates/pop-gcode/tests/fixtures have them, and
        // as BAM! names the printer.
        for (slicers, bam) in [
            (&["ENDER3V2", "Creality Ender-3 V2"][..], "Ender-3 V2"),
            (&["MK4S"][..], "Original Prusa MK4S"),
            (&["MK4S"][..], "Prusa MK4S"),
            (&["Bambu Lab A1 mini"][..], "A1 mini"),
            (&["Creality Ender-3"][..], "Ender 3"),
            (&["Ultimaker S5"][..], "S5"),
        ] {
            for s in slicers {
                assert_eq!(fit(Some(s), Some(bam), &[]), ModelFit::Same, "{s} on {bam}");
            }
        }
    }

    #[test]
    fn a_near_model_is_another_model() {
        for (file, printer) in [
            ("Creality Ender-3", "Ender-3 V2"),
            ("Ender-3 V2", "Ender-3"),
            ("MK4", "MK4S"),
            ("Bambu Lab A1 mini", "A1"),
            ("X1C", "X1E"),
        ] {
            assert_eq!(
                fit(Some(file), Some(printer), &[]),
                ModelFit::Other,
                "{file} on {printer}"
            );
        }
    }

    #[test]
    fn a_maker_alone_is_kept_and_nothing_is_none() {
        assert_eq!(canonical("Prusa"), "prusa");
        assert_eq!(canonical("Bambu Lab"), "bambulab");
        assert_eq!(canonical("Prusa  MK3.9 "), "mk39");
        assert_eq!(canonical("Café Printer"), "caféprinter");
        assert_eq!(fit(None, Some("MK4S"), &[]), ModelFit::FileSaysNone);
        assert_eq!(fit(Some(" - "), Some("MK4S"), &[]), ModelFit::FileSaysNone);
        assert_eq!(fit(Some("MK4S"), None, &[]), ModelFit::PrinterSaysNone);
        assert_eq!(fit(None, None, &[]), ModelFit::FileSaysNone);
    }

    #[test]
    fn an_alias_joins_one_way() {
        let aliases = [("mk4".to_owned(), "mk4s".to_owned())];
        assert_eq!(
            fit(Some("MK4"), Some("Prusa MK4S"), &aliases),
            ModelFit::Alias
        );
        // A file for the MK4S is not said to run on an MK4.
        assert_eq!(fit(Some("MK4S"), Some("MK4"), &aliases), ModelFit::Other);
        assert!(ModelFit::Alias.fits() && ModelFit::Same.fits());
        for f in [
            ModelFit::Other,
            ModelFit::FileSaysNone,
            ModelFit::PrinterSaysNone,
        ] {
            assert!(!f.fits(), "{f:?}");
        }
    }

    fn plate(index: u32, model: Option<&str>) -> PrintPlate {
        PrintPlate {
            index,
            slicer: None,
            printer_model: model.map(str::to_owned),
            nozzles_mm: Vec::new(),
            estimated_seconds: None,
            filaments: Vec::new(),
            total_grams: None,
            has_thumbnail: false,
        }
    }

    #[test]
    fn printers_every_plate_fits_come_first() {
        let tower = |id: &str, name: &str, model: Option<&str>| TowerModel {
            id: id.into(),
            name: name.into(),
            model: model.map(str::to_owned),
        };
        let printers = [
            tower("a", "Alder", Some("Ender-3")),
            tower("b", "Birch", Some("Ender-3 V2")),
            tower("c", "Cedar", None),
            tower("d", "Ash", Some("Ender-3 V2")),
        ];
        let got = printers_for(
            &[plate(1, Some("ENDER3V2")), plate(2, Some("Ender-3 V2"))],
            &printers,
            &[],
        );
        let order: Vec<(&str, bool)> = got.iter().map(|p| (p.name.as_str(), p.fits)).collect();
        assert_eq!(
            order,
            [
                ("Ash", true),
                ("Birch", true),
                ("Alder", false),
                ("Cedar", false)
            ]
        );
        assert_eq!(got[3].plates[0].fit, ModelFit::PrinterSaysNone);
        // One plate for another printer and the print does not fit.
        let mixed = printers_for(
            &[plate(1, Some("ENDER3V2")), plate(2, Some("Ender-3"))],
            &printers,
            &[],
        );
        assert!(mixed.iter().all(|p| !p.fits), "{mixed:#?}");
        // No plates at all fit nothing.
        assert!(printers_for(&[], &printers, &[]).iter().all(|p| !p.fits));
    }
}
