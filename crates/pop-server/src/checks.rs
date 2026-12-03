//! The checks that can stop a print being sent (#43): the engine, how each
//! is set, and what each asks (#44).
//!
//! Every check is **off** (not run), **warn** (the member is told why, and may
//! carry on, which is audited) or **block** (the print may not go). Each has a
//! tower-wide setting, and an admin may set it otherwise for one printer: a
//! printer's own setting wins. A check never set is as [`default_mode`]
//! says.
//!
//! Every result names its check and says why in words for the member, passed
//! or not, so the kiosk can show the whole list.

use std::{collections::HashMap, future::Future};

use axum::{
    Extension, Json,
    extract::{Path, State, rejection::JsonRejection},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use sqlx::SqlitePool;

use pop_integrations::printers::FieldMap;

use crate::{
    AppState,
    api::{
        ApiError, AuditKind, CheckKind, CheckMode, CheckOverride, CheckSetting, CheckSettings,
        CheckVerdict, ModelFit, NewCheckMode, PrintCheck, PrintPlate, User,
    },
    audit::{self, Actor, Event},
};

/// Every check, in the order they run and are shown.
pub const ALL: [CheckKind; 5] = [
    CheckKind::Training,
    CheckKind::BedCleared,
    CheckKind::Model,
    CheckKind::Material,
    CheckKind::Filament,
];

/// How a check is set until an admin says otherwise. Training and a cleared
/// bed block: one is a rule of the space, the other a print on a print. The
/// model and the material warn: a member may know better than the file. So
/// does the filament: the shelf is as last weighed, and BAM! itself refuses
/// a spool more than it has when the print is sent (#78).
pub fn default_mode(check: CheckKind) -> CheckMode {
    match check {
        CheckKind::Training | CheckKind::BedCleared => CheckMode::Block,
        CheckKind::Model | CheckKind::Material | CheckKind::Filament => CheckMode::Warn,
    }
}

/// A check's name, as members see it in front of its reason.
pub fn label(check: CheckKind) -> &'static str {
    match check {
        CheckKind::Training => "Training",
        CheckKind::BedCleared => "Bed",
        CheckKind::Model => "Printer model",
        CheckKind::Material => "Material",
        CheckKind::Filament => "Filament",
    }
}

fn mode_str(m: CheckMode) -> &'static str {
    match m {
        CheckMode::Off => "off",
        CheckMode::Warn => "warn",
        CheckMode::Block => "block",
    }
}

fn mode_from(s: &str) -> Option<CheckMode> {
    match s {
        "off" => Some(CheckMode::Off),
        "warn" => Some(CheckMode::Warn),
        "block" => Some(CheckMode::Block),
        _ => None,
    }
}

fn kind_str(k: CheckKind) -> &'static str {
    match k {
        CheckKind::Training => "training",
        CheckKind::BedCleared => "bed_cleared",
        CheckKind::Model => "model",
        CheckKind::Material => "material",
        CheckKind::Filament => "filament",
    }
}

fn kind_from(s: &str) -> Option<CheckKind> {
    ALL.into_iter().find(|k| kind_str(*k) == s)
}

/// How every check is set, as last read.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Modes {
    tower: HashMap<CheckKind, CheckMode>,
    printers: HashMap<(String, CheckKind), CheckMode>,
}

impl Modes {
    pub async fn load(db: &SqlitePool) -> Result<Self, sqlx::Error> {
        let rows: Vec<(String, String, String)> =
            sqlx::query_as("SELECT kind, bam_id, mode FROM check_modes")
                .fetch_all(db)
                .await?;
        let mut m = Self::default();
        // A row this build cannot read is left out: its check is then as the
        // tower or the default says, never off by accident.
        for (kind, bam_id, mode) in rows {
            let (Some(kind), Some(mode)) = (kind_from(&kind), mode_from(&mode)) else {
                continue;
            };
            if bam_id.is_empty() {
                m.tower.insert(kind, mode);
            } else {
                m.printers.insert((bam_id, kind), mode);
            }
        }
        Ok(m)
    }

    /// How `check` is set tower-wide.
    pub fn tower(&self, check: CheckKind) -> CheckMode {
        self.tower
            .get(&check)
            .copied()
            .unwrap_or_else(|| default_mode(check))
    }

    /// How `check` is set for `printer`: its own setting, or the tower's.
    pub fn mode(&self, printer: &str, check: CheckKind) -> CheckMode {
        self.printers
            .get(&(printer.to_owned(), check))
            .copied()
            .unwrap_or_else(|| self.tower(check))
    }
}

/// What a check found, in words for the member.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Pass(String),
    Fail(String),
}

/// Run every check that is not off for `printer`, as `modes` sets them,
/// asking `check` for each: whether the print may go, and what to warn of.
pub async fn run<F, Fut>(modes: &Modes, printer: &str, mut check: F) -> CheckVerdict
where
    F: FnMut(CheckKind) -> Fut,
    Fut: Future<Output = Outcome>,
{
    let mut results = Vec::new();
    for kind in ALL {
        let mode = modes.mode(printer, kind);
        if mode == CheckMode::Off {
            continue;
        }
        let (passed, why) = match check(kind).await {
            Outcome::Pass(w) => (true, w),
            Outcome::Fail(w) => (false, w),
        };
        results.push(PrintCheck {
            check: kind,
            mode,
            passed,
            reason: format!("{}: {why}", label(kind)),
        });
    }
    let failed = |m: CheckMode| results.iter().any(|r| !r.passed && r.mode == m);
    CheckVerdict {
        blocked: failed(CheckMode::Block),
        warned: failed(CheckMode::Warn),
        results,
    }
}

/// Record that `member` sent `print` to `printer` past what `verdict` warned
/// of: what each warning said. Nothing is recorded when nothing warned. A
/// blocked verdict is never carried past, so it is refused here too.
pub async fn carried_on(
    conn: &mut sqlx::SqliteConnection,
    member: &User,
    printer: &str,
    print: &str,
    verdict: &CheckVerdict,
) -> Result<(), CarryOnError> {
    if verdict.blocked {
        return Err(CarryOnError::Blocked);
    }
    if !verdict.warned {
        return Ok(());
    }
    let warnings: Vec<&str> = verdict
        .results
        .iter()
        .filter(|r| !r.passed && r.mode == CheckMode::Warn)
        .map(|r| r.reason.as_str())
        .collect();
    audit::record(
        conn,
        &Actor::user(member.id, &member.name),
        Event {
            kind: AuditKind::ChecksOverridden,
            printer: None,
            subject: Some((member.id, &member.name)),
            summary: format!(
                "{} sent {print:?} to {printer} past {}: {}",
                member.name,
                if warnings.len() == 1 {
                    "a warning"
                } else {
                    "warnings"
                },
                warnings.join(" ")
            ),
        },
    )
    .await
    .map_err(CarryOnError::Database)
}

#[derive(Debug)]
pub enum CarryOnError {
    /// A check that blocks failed.
    Blocked,
    Database(sqlx::Error),
}

/// A printer on the tower, from BAM!'s view: its asset, if it is one.
async fn on_tower(
    state: &AppState,
    id: &str,
) -> Result<Option<pop_integrations::bam::Asset>, sqlx::Error> {
    let Some(view) = state.bam_view.as_ref() else {
        return Ok(None);
    };
    let asset = view
        .borrow()
        .assets
        .iter()
        .find(|a| a.asset.id == id)
        .cloned();
    let Some(asset) = asset else {
        return Ok(None);
    };
    let decided = crate::tower::states(&state.db).await?;
    Ok((decided.get(id) == Some(&crate::api::TowerState::Added)).then_some(asset))
}

/// Training (#17): may the member use the printer?
async fn training(
    state: &AppState,
    me: &User,
    asset: &pop_integrations::bam::Asset,
    fields: &FieldMap,
) -> Outcome {
    let (training, css_tool) = pop_integrations::printers::needs(asset, fields);
    let needs_none = match state.training.source {
        crate::config::TrainingSource::Local => training.is_none(),
        crate::config::TrainingSource::Css => css_tool.is_none(),
    };
    let needs = crate::training::Needs { training, css_tool };
    match crate::training::may_use(
        &state.db,
        &state.training,
        state.sign_ins.as_ref(),
        me,
        &needs,
    )
    .await
    {
        crate::training::Verdict::May if needs_none => {
            Outcome::Pass("this printer needs no training.".into())
        }
        crate::training::Verdict::May => Outcome::Pass("you're trained on this printer.".into()),
        crate::training::Verdict::MayNot(why) => Outcome::Fail(why),
    }
}

/// The bed (#36): is the last print off it?
fn bed(on_bed: Option<&crate::api::OnBed>) -> Outcome {
    match on_bed {
        None => Outcome::Pass("the bed is clear.".into()),
        Some(b) => {
            let what = match b.job.as_ref() {
                Some(j) => {
                    let print = crate::models::print_name(&j.name);
                    match j.owner.as_deref().and_then(crate::notices::first_name) {
                        Some(who) => format!("{who}'s {print} is"),
                        None => format!("{print} is"),
                    }
                }
                None => "the last print is".to_owned(),
            };
            Outcome::Fail(format!(
                "{what} still on the bed. Take it off and say the bed is cleared first."
            ))
        }
    }
}

/// The printer model (#24): was the plate sliced for this printer? A file
/// or a printer that does not say passes, saying so: the check cannot tell.
fn model(plate: &PrintPlate, printer: Option<&str>, aliases: &[(String, String)]) -> Outcome {
    let file = plate.printer_model.as_deref();
    match crate::models::fit(file, printer, aliases) {
        ModelFit::Same | ModelFit::Alias => Outcome::Pass(format!(
            "it was sliced for this printer, the {}.",
            printer.unwrap_or_default()
        )),
        ModelFit::Other => Outcome::Fail(format!(
            "it was sliced for the {}, and this printer is the {}. Slice it again for this one.",
            file.unwrap_or_default(),
            printer.unwrap_or_default()
        )),
        ModelFit::FileSaysNone => {
            Outcome::Pass("the file doesn't say what printer it was sliced for.".into())
        }
        ModelFit::PrinterSaysNone => {
            Outcome::Pass("BAM! doesn't say what model this printer is.".into())
        }
    }
}

/// The material: does the printer take every filament the plate uses? A
/// file or a printer that does not say passes, saying so.
fn material(plate: &PrintPlate, takes: &[String]) -> Outcome {
    let mut uses: Vec<&str> = plate
        .filaments
        .iter()
        .filter_map(|f| f.material.as_deref())
        .map(str::trim)
        .filter(|m| !m.is_empty())
        .collect();
    uses.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
    if uses.is_empty() {
        return Outcome::Pass("the file doesn't say what filament it uses.".into());
    }
    if takes.is_empty() {
        return Outcome::Pass("BAM! doesn't say what this printer takes.".into());
    }
    let taken = |m: &str| takes.iter().any(|t| t.trim().eq_ignore_ascii_case(m));
    let missing: Vec<&str> = uses.iter().copied().filter(|m| !taken(m)).collect();
    let list = |xs: &[&str]| match xs {
        [] => String::new(),
        [one] => (*one).to_owned(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    };
    let takes: Vec<&str> = takes.iter().map(String::as_str).collect();
    if missing.is_empty() {
        Outcome::Pass(format!("this printer takes {}.", list(&uses)))
    } else {
        Outcome::Fail(format!(
            "the print uses {}, and this printer takes {}.",
            list(&missing),
            list(&takes)
        ))
    }
}

/// What a plate needs of each material, as its file says: each filament's
/// grams by its material, or the plate's total under the one material all
/// its filaments are (or none, when they don't say). Grams, rounded up.
pub fn needs(plate: &PrintPlate) -> Vec<(Option<String>, i64)> {
    let mut out: Vec<(Option<String>, f64)> = Vec::new();
    let named = |m: &Option<String>| {
        m.as_deref()
            .map(str::trim)
            .filter(|m| !m.is_empty())
            .map(str::to_owned)
    };
    for f in &plate.filaments {
        let Some(g) = f.grams.filter(|g| *g > 0.0) else {
            continue;
        };
        let m = named(&f.material);
        match out.iter_mut().find(|(n, _)| {
            n.as_deref().map(str::to_lowercase) == m.as_deref().map(str::to_lowercase)
        }) {
            Some((_, sum)) => *sum += g,
            None => out.push((m, g)),
        }
    }
    if out.is_empty()
        && let Some(total) = plate.total_grams.filter(|g| *g > 0.0)
    {
        let mut ms: Vec<Option<String>> =
            plate.filaments.iter().map(|f| named(&f.material)).collect();
        ms.dedup_by(|a, b| {
            a.as_deref().map(str::to_lowercase) == b.as_deref().map(str::to_lowercase)
        });
        let m = match ms.as_slice() {
            [one] => one.clone(),
            _ => None,
        };
        out.push((m, total));
    }
    out.into_iter().map(|(m, g)| (m, g.ceil() as i64)).collect()
}

/// The filament: does the shelf have enough of each material the plate
/// uses (#78)? As every screen is sent it: BAM!'s spools, added up. A POP
/// that reads no filament, or a file that doesn't say, passes, saying so.
pub fn filament(stock: Option<&crate::api::FilamentStock>, plate: &PrintPlate) -> Outcome {
    let Some(stock) = stock else {
        return Outcome::Pass("POP doesn't read the filament from BAM!.".into());
    };
    let needs = needs(plate);
    if needs.is_empty() {
        return Outcome::Pass("the file doesn't say how much filament it uses.".into());
    }
    let mut has = Vec::new();
    for (m, needed) in &needs {
        let on_shelf: i64 = stock
            .colors
            .iter()
            .filter(|c| match m {
                Some(m) => c
                    .material
                    .as_deref()
                    .is_some_and(|x| x.trim().eq_ignore_ascii_case(m)),
                None => true,
            })
            .map(|c| c.grams)
            .sum();
        let what = m.clone().unwrap_or_else(|| "filament".into());
        if *needed > on_shelf {
            return Outcome::Fail(format!(
                "the print needs about {} of {what}, and the shelf has {}.",
                weight(*needed),
                weight(on_shelf)
            ));
        }
        has.push(format!("{} of {what}", weight(on_shelf)));
    }
    Outcome::Pass(format!("the shelf has {}.", has.join(" and ")))
}

/// "640 g", or "2.1 kg" from a kilogram on, as the shelf shows it.
pub fn weight(grams: i64) -> String {
    if grams < 1000 {
        return format!("{grams} g");
    }
    let tenths = (grams + 50) / 100;
    if tenths % 10 == 0 {
        format!("{} kg", tenths / 10)
    } else {
        format!("{}.{} kg", tenths / 10, tenths % 10)
    }
}

/// Every check for sending `print`'s plate `plate` to the printer `printer`
/// on the tower, as `me`: None when either is not theirs to send, or not
/// there.
pub async fn for_print(
    state: &AppState,
    me: &User,
    print: &str,
    printer: &str,
    plate: Option<u32>,
) -> Result<Option<CheckVerdict>, sqlx::Error> {
    let Some(print) = crate::prints::visible(&state.db, me, print).await? else {
        return Ok(None);
    };
    if print.expired_at.is_some() {
        return Ok(None);
    }
    let plate = match plate {
        Some(i) => print.plates.iter().find(|p| p.index == i),
        None => print.plates.first(),
    };
    let Some(plate) = plate.cloned() else {
        return Ok(None);
    };
    let Some(asset) = on_tower(state, printer).await? else {
        return Ok(None);
    };
    let fields = state
        .bam
        .as_ref()
        .map_or_else(FieldMap::default, |b| b.fields.clone());
    let printer_model = asset
        .field_values
        .get(&fields.model)
        .map(|v| v.trim())
        .filter(|v| !v.is_empty())
        .map(str::to_owned);
    let takes = pop_integrations::printers::materials(&asset, &fields);
    let aliases = crate::models::canonical_aliases(&state.db).await?;
    let on_bed = state.beds.on_bed(printer).await?;
    let modes = Modes::load(&state.db).await?;
    let stock = state.filament.as_ref().map(|f| f.stock());
    let verdict = run(&modes, printer, |kind| {
        let stock = &stock;
        let (asset, fields, plate) = (&asset, &fields, &plate);
        let (printer_model, takes, aliases, on_bed) = (&printer_model, &takes, &aliases, &on_bed);
        async move {
            match kind {
                CheckKind::Training => training(state, me, asset, fields).await,
                CheckKind::BedCleared => bed(on_bed.as_ref()),
                CheckKind::Model => model(plate, printer_model.as_deref(), aliases),
                CheckKind::Material => material(plate, takes),
                CheckKind::Filament => filament(stock.as_ref(), plate),
            }
        }
    })
    .await;
    Ok(Some(verdict))
}

/// Which plate, for a print with more than one.
#[derive(Debug, serde::Deserialize)]
pub struct WhichPlate {
    plate: Option<u32>,
}

/// `GET /api/prints/{id}/printers/{bam_id}/checks`: every check for sending
/// the print, or its plate `?plate=`, to a printer on the tower.
pub async fn check(
    State(state): State<AppState>,
    Extension(me): Extension<User>,
    Path((id, printer)): Path<(String, String)>,
    axum::extract::Query(which): axum::extract::Query<WhichPlate>,
) -> Response {
    match for_print(&state, &me, &id, &printer, which.plate).await {
        Ok(Some(v)) => Json(v).into_response(),
        Ok(None) => error(
            StatusCode::NOT_FOUND,
            "you have no such print waiting, or there's no such printer on the tower",
        ),
        Err(e) => error(StatusCode::SERVICE_UNAVAILABLE, e.to_string()),
    }
}

fn error(code: StatusCode, msg: impl Into<String>) -> Response {
    (code, Json(ApiError { error: msg.into() })).into_response()
}

fn no_such_check(s: &str) -> Response {
    error(
        StatusCode::NOT_FOUND,
        format!(
            "there is no check {s:?}: the checks are {}",
            ALL.map(kind_str).join(", ")
        ),
    )
}

/// `GET /api/admin/checks`: every check tower-wide, and each printer's own.
pub async fn list(State(state): State<AppState>) -> Response {
    match Modes::load(&state.db).await {
        Ok(m) => {
            let mut overrides: Vec<CheckOverride> = m
                .printers
                .iter()
                .map(|((printer, check), mode)| CheckOverride {
                    printer: printer.clone(),
                    check: *check,
                    mode: *mode,
                })
                .collect();
            // By printer, then in the order the checks run.
            let at = |k: CheckKind| ALL.iter().position(|a| *a == k);
            overrides.sort_by(|a, b| (&a.printer, at(a.check)).cmp(&(&b.printer, at(b.check))));
            Json(CheckSettings {
                tower: ALL
                    .map(|check| CheckSetting {
                        check,
                        mode: m.tower(check),
                    })
                    .to_vec(),
                overrides,
            })
            .into_response()
        }
        Err(e) => error(StatusCode::SERVICE_UNAVAILABLE, e.to_string()),
    }
}

async fn set(
    state: &AppState,
    admin: &User,
    bam_id: &str,
    check: &str,
    body: Result<Json<NewCheckMode>, JsonRejection>,
) -> Response {
    let Some(check) = kind_from(check) else {
        return no_such_check(check);
    };
    let Json(body) = match body {
        Ok(b) => b,
        Err(e) => return error(StatusCode::BAD_REQUEST, e.body_text()),
    };
    let tower = bam_id.is_empty();
    if tower && body.mode.is_none() {
        return error(
            StatusCode::BAD_REQUEST,
            "mode: off, warn or block. A check is always set tower-wide",
        );
    }
    let what = if tower {
        "the tower".to_owned()
    } else {
        format!("the printer {bam_id}")
    };
    let done = async {
        let mut tx = state.db.begin().await?;
        let summary = match body.mode {
            Some(mode) => {
                sqlx::query(
                    "INSERT INTO check_modes (kind, bam_id, mode) VALUES (?, ?, ?) \
                     ON CONFLICT (kind, bam_id) DO UPDATE SET mode = excluded.mode",
                )
                .bind(kind_str(check))
                .bind(bam_id)
                .bind(mode_str(mode))
                .execute(&mut *tx)
                .await?;
                format!(
                    "{} set the {} check to {} for {what}",
                    admin.name,
                    label(check).to_lowercase(),
                    mode_str(mode)
                )
            }
            None => {
                sqlx::query("DELETE FROM check_modes WHERE kind = ? AND bam_id = ?")
                    .bind(kind_str(check))
                    .bind(bam_id)
                    .execute(&mut *tx)
                    .await?;
                format!(
                    "{} set the {} check for {what} back to the tower's",
                    admin.name,
                    label(check).to_lowercase()
                )
            }
        };
        audit::record(
            &mut tx,
            &Actor::user(admin.id, &admin.name),
            Event {
                kind: AuditKind::CheckModeSet,
                printer: (!tower).then_some(bam_id),
                subject: None,
                summary,
            },
        )
        .await?;
        tx.commit().await
    }
    .await;
    match done {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(e) => error(StatusCode::SERVICE_UNAVAILABLE, e.to_string()),
    }
}

/// `PUT /api/admin/checks/{check}`: how a check behaves tower-wide.
pub async fn set_tower(
    State(state): State<AppState>,
    Extension(admin): Extension<User>,
    Path(check): Path<String>,
    body: Result<Json<NewCheckMode>, JsonRejection>,
) -> Response {
    set(&state, &admin, "", &check, body).await
}

/// `PUT /api/admin/printers/{bam_id}/checks/{check}`: how a check behaves
/// for one printer, or, with a null mode, as the tower's does.
pub async fn set_printer(
    State(state): State<AppState>,
    Extension(admin): Extension<User>,
    Path((bam_id, check)): Path<(String, String)>,
    body: Result<Json<NewCheckMode>, JsonRejection>,
) -> Response {
    if bam_id.trim().is_empty() {
        return error(StatusCode::NOT_FOUND, "There's no such printer.");
    }
    set(&state, &admin, &bam_id, &check, body).await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn modes(tower: &[(CheckKind, CheckMode)], printers: &[(&str, CheckKind, CheckMode)]) -> Modes {
        Modes {
            tower: tower.iter().copied().collect(),
            printers: printers
                .iter()
                .map(|(p, k, m)| (((*p).to_owned(), *k), *m))
                .collect(),
        }
    }

    /// Every check fails, saying so.
    async fn all_fail(m: &Modes, printer: &str) -> CheckVerdict {
        run(m, printer, |k| async move {
            Outcome::Fail(format!("{k:?} failed"))
        })
        .await
    }

    #[tokio::test]
    async fn each_mode_does_what_it_says() {
        use CheckKind::*;
        use CheckMode::*;
        for (mode, ran, blocked, warned) in [
            (Off, false, false, false),
            (Warn, true, false, true),
            (Block, true, true, false),
        ] {
            let m = modes(
                &[
                    (Training, Off),
                    (BedCleared, Off),
                    (Model, mode),
                    (Material, Off),
                    (Filament, Off),
                ],
                &[],
            );
            let v = all_fail(&m, "p").await;
            assert_eq!(v.results.len(), usize::from(ran), "{mode:?}");
            assert_eq!((v.blocked, v.warned), (blocked, warned), "{mode:?}");
            // Passing, nothing is blocked or warned of, whatever the mode.
            let pass = run(&m, "p", |_| async { Outcome::Pass("fine".into()) }).await;
            assert!(!pass.blocked && !pass.warned, "{mode:?}");
            assert_eq!(pass.results.len(), usize::from(ran));
        }
    }

    #[tokio::test]
    async fn a_result_names_its_check_and_says_why() {
        let m = modes(&[], &[]);
        let v = run(&m, "p", |k| async move {
            if k == CheckKind::Model {
                Outcome::Fail("it was sliced for an MK4S".into())
            } else {
                Outcome::Pass("fine".into())
            }
        })
        .await;
        let reasons: Vec<(&str, bool)> = v
            .results
            .iter()
            .map(|r| (r.reason.as_str(), r.passed))
            .collect();
        assert_eq!(
            reasons,
            [
                ("Training: fine", true),
                ("Bed: fine", true),
                ("Printer model: it was sliced for an MK4S", false),
                ("Material: fine", true),
                ("Filament: fine", true),
            ]
        );
        assert!(v.warned && !v.blocked, "the model warns by default");
    }

    #[tokio::test]
    async fn a_printers_own_setting_wins_over_the_towers() {
        use CheckKind::*;
        use CheckMode::*;
        let m = modes(
            &[(Model, Block)],
            &[("voron", Model, Off), ("mk4", Material, Block)],
        );
        assert_eq!(m.mode("voron", Model), Off);
        assert_eq!(m.mode("ender", Model), Block, "the tower's");
        assert_eq!(m.mode("mk4", Material), Block);
        assert_eq!(m.mode("voron", Material), Warn, "the default");
        assert!(
            !all_fail(&m, "voron")
                .await
                .results
                .iter()
                .any(|r| r.check == Model)
        );
    }

    #[test]
    fn unset_checks_are_as_the_defaults_say() {
        let m = Modes::default();
        assert_eq!(m.tower(CheckKind::Training), CheckMode::Block);
        assert_eq!(m.tower(CheckKind::BedCleared), CheckMode::Block);
        assert_eq!(m.tower(CheckKind::Model), CheckMode::Warn);
        assert_eq!(m.tower(CheckKind::Material), CheckMode::Warn);
        for k in ALL {
            assert_eq!(kind_from(kind_str(k)), Some(k));
            // As the API writes it, so a path names a check as its body does.
            assert_eq!(serde_json::to_value(k).unwrap(), kind_str(k));
        }
        for m in [CheckMode::Off, CheckMode::Warn, CheckMode::Block] {
            assert_eq!(mode_from(mode_str(m)), Some(m));
        }
    }
}
