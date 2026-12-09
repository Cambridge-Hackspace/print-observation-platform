//! Requesting a color (#81): a member asks the space for a material in a
//! color, with a note, and other members back it. Funding comes through the
//! space's Throne wishlist (#82, #83); everyone backing a request is told
//! when it arrives (#85).
//!
//! One open request per material and color: asking for one already asked
//! for backs it instead, so support gathers in one place.

use axum::{
    Extension, Json,
    extract::{Path, State, rejection::JsonRejection},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use sqlx::SqlitePool;

use crate::{
    AppState,
    api::{ApiError, FilamentRequest, NewFilamentRequest, Role, User},
    audit::{self, Actor, Event},
    users::now,
};

/// The longest a material, a color and a note may be.
pub const MATERIAL_MAX: usize = 40;
pub const COLOR_MAX: usize = 60;
pub const NOTE_MAX: usize = 280;

fn said(code: StatusCode, words: impl Into<String>) -> Response {
    (
        code,
        Json(ApiError {
            error: words.into(),
        }),
    )
        .into_response()
}

fn unavailable(e: sqlx::Error) -> Response {
    said(StatusCode::SERVICE_UNAVAILABLE, e.to_string())
}

/// Every request, newest first, as `me` sees it.
pub async fn list(db: &SqlitePool, me: Option<i64>) -> Result<Vec<FilamentRequest>, sqlx::Error> {
    type Row = (
        i64,
        String,
        String,
        String,
        String,
        i64,
        Option<String>,
        Option<i64>,
        i64,
        Option<i64>,
        Option<i64>,
        Option<i64>,
    );
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT id, material, color, note, asked_by, asked_at, throne_item, goal_cents, \
         raised_cents, funded_at, ordered_at, received_at FROM filament_requests \
         ORDER BY asked_at DESC, id DESC",
    )
    .fetch_all(db)
    .await?;
    let backing: Vec<(i64, i64, String)> = sqlx::query_as(
        "SELECT s.request_id, s.user_id, u.name FROM filament_request_supporters s \
         JOIN users u ON u.id = s.user_id ORDER BY s.at, s.rowid",
    )
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .map(
            |(
                id,
                material,
                color,
                note,
                asked_by,
                asked_at,
                throne_item,
                goal_cents,
                raised_cents,
                funded_at,
                ordered_at,
                received_at,
            )| {
                let theirs: Vec<&(i64, i64, String)> =
                    backing.iter().filter(|(r, _, _)| *r == id).collect();
                FilamentRequest {
                    id,
                    material,
                    color,
                    note,
                    asked_by,
                    asked_at,
                    supporters: theirs.iter().map(|(_, _, n)| n.clone()).collect(),
                    mine: me.is_some_and(|me| theirs.iter().any(|(_, u, _)| *u == me)),
                    throne_item,
                    goal_cents,
                    raised_cents,
                    funded_at,
                    ordered_at,
                    received_at,
                }
            },
        )
        .collect())
}

/// `GET /api/requests`: every color asked for (#81).
pub async fn get_all(State(state): State<AppState>, me: Option<Extension<User>>) -> Response {
    match list(&state.db, me.map(|Extension(u)| u.id)).await {
        Ok(r) => Json(r).into_response(),
        Err(e) => unavailable(e),
    }
}

/// `GET /api/wishlist` (#57): where members chip in.
pub async fn wishlist(State(state): State<AppState>) -> Response {
    Json(crate::api::Wishlist {
        url: state.wishlist.clone(),
    })
    .into_response()
}

/// Text from a form: trimmed, its inner runs of space made one.
fn tidy(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// `POST /api/requests`: ask for a color, or back it if it's asked for.
pub async fn ask(
    State(state): State<AppState>,
    Extension(me): Extension<User>,
    body: Result<Json<NewFilamentRequest>, JsonRejection>,
) -> Response {
    let Json(body) = match body {
        Ok(b) => b,
        Err(e) => return said(StatusCode::BAD_REQUEST, e.body_text()),
    };
    let (material, color, note) = (
        tidy(&body.material),
        tidy(&body.color),
        body.note.trim().to_owned(),
    );
    for (what, v, max) in [
        ("material", &material, MATERIAL_MAX),
        ("color", &color, COLOR_MAX),
    ] {
        if v.is_empty() {
            return said(StatusCode::BAD_REQUEST, format!("Say which {what}."));
        }
        if v.chars().count() > max {
            return said(
                StatusCode::BAD_REQUEST,
                format!("A {what} is at most {max} characters."),
            );
        }
    }
    if note.chars().count() > NOTE_MAX {
        return said(
            StatusCode::BAD_REQUEST,
            format!("A note is at most {NOTE_MAX} characters."),
        );
    }
    let at = now();
    let made = async {
        let mut tx = state.db.begin().await?;
        let already: Option<i64> = sqlx::query_scalar(
            "SELECT id FROM filament_requests WHERE lower(material) = lower(?) \
             AND lower(color) = lower(?)",
        )
        .bind(&material)
        .bind(&color)
        .fetch_optional(&mut *tx)
        .await?;
        let (id, new) = match already {
            Some(id) => (id, false),
            None => {
                let id = sqlx::query(
                    "INSERT INTO filament_requests (material, color, note, user_id, asked_by, \
                     asked_at) VALUES (?, ?, ?, ?, ?, ?)",
                )
                .bind(&material)
                .bind(&color)
                .bind(&note)
                .bind(me.id)
                .bind(&me.name)
                .bind(at)
                .execute(&mut *tx)
                .await?
                .last_insert_rowid();
                (id, true)
            }
        };
        sqlx::query(
            "INSERT INTO filament_request_supporters (request_id, user_id, at) VALUES (?, ?, ?) \
             ON CONFLICT DO NOTHING",
        )
        .bind(id)
        .bind(me.id)
        .bind(at)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok::<_, sqlx::Error>((id, new))
    }
    .await;
    let (id, new) = match made {
        Ok(m) => m,
        Err(e) => return unavailable(e),
    };
    match list(&state.db, Some(me.id)).await {
        Ok(all) => match all.into_iter().find(|r| r.id == id) {
            Some(r) => (
                if new {
                    StatusCode::CREATED
                } else {
                    StatusCode::OK
                },
                Json(r),
            )
                .into_response(),
            None => said(StatusCode::NOT_FOUND, "That request was just withdrawn."),
        },
        Err(e) => unavailable(e),
    }
}

/// `POST /api/requests/{id}/support`: back a request.
pub async fn back(
    State(state): State<AppState>,
    Extension(me): Extension<User>,
    Path(id): Path<i64>,
) -> Response {
    let r = sqlx::query(
        "INSERT INTO filament_request_supporters (request_id, user_id, at) \
         SELECT id, ?, ? FROM filament_requests WHERE id = ? ON CONFLICT DO NOTHING",
    )
    .bind(me.id)
    .bind(now())
    .bind(id)
    .execute(&state.db)
    .await;
    match r {
        Err(e) => unavailable(e),
        Ok(_) => answer(&state.db, &me, id).await,
    }
}

/// `DELETE /api/requests/{id}/support`: stop backing a request. The asker's
/// own backing is its asking: they withdraw it instead.
pub async fn unback(
    State(state): State<AppState>,
    Extension(me): Extension<User>,
    Path(id): Path<i64>,
) -> Response {
    let asker: Option<Option<i64>> =
        match sqlx::query_scalar("SELECT user_id FROM filament_requests WHERE id = ?")
            .bind(id)
            .fetch_optional(&state.db)
            .await
        {
            Ok(a) => a,
            Err(e) => return unavailable(e),
        };
    match asker {
        None => return said(StatusCode::NOT_FOUND, "There's no such request."),
        Some(Some(a)) if a == me.id => {
            return said(
                StatusCode::CONFLICT,
                "You asked for this one: withdraw it instead.",
            );
        }
        Some(_) => {}
    }
    if let Err(e) =
        sqlx::query("DELETE FROM filament_request_supporters WHERE request_id = ? AND user_id = ?")
            .bind(id)
            .bind(me.id)
            .execute(&state.db)
            .await
    {
        return unavailable(e);
    }
    answer(&state.db, &me, id).await
}

async fn answer(db: &SqlitePool, me: &User, id: i64) -> Response {
    match list(db, Some(me.id)).await {
        Ok(all) => match all.into_iter().find(|r| r.id == id) {
            Some(r) => Json(r).into_response(),
            None => said(StatusCode::NOT_FOUND, "There's no such request."),
        },
        Err(e) => unavailable(e),
    }
}

/// The longest a Throne item's name may be.
pub const ITEM_MAX: usize = 200;
/// The most a goal may be, in cents: $10,000.
pub const GOAL_MAX: i64 = 1_000_000;

/// Dollars and cents: "$22.00".
pub fn dollars(cents: i64) -> String {
    format!("${}.{:02}", cents / 100, cents % 100)
}

/// `PUT /api/admin/requests/{id}/throne` (#82): link a request to the item
/// on the space's Throne wishlist it is for, by its exact name (Throne's
/// webhooks name an item, and carry no id), with what it costs; or unlink
/// it. An item is one request's. Recorded.
pub async fn link(
    State(state): State<AppState>,
    Extension(me): Extension<User>,
    Path(id): Path<i64>,
    body: Result<Json<crate::api::ThroneLink>, JsonRejection>,
) -> Response {
    let Json(body) = match body {
        Ok(b) => b,
        Err(e) => return said(StatusCode::BAD_REQUEST, e.body_text()),
    };
    // Exactly as Throne has it, but for space either side, which no one
    // means.
    let item = body
        .item
        .as_deref()
        .map(str::trim)
        .filter(|i| !i.is_empty())
        .map(str::to_owned);
    if item.as_ref().is_some_and(|i| i.chars().count() > ITEM_MAX) {
        return said(
            StatusCode::BAD_REQUEST,
            format!("A Throne item's name is at most {ITEM_MAX} characters."),
        );
    }
    let goal = if item.is_some() {
        body.goal_cents
    } else {
        None
    };
    if goal.is_some_and(|g| !(1..=GOAL_MAX).contains(&g)) {
        return said(
            StatusCode::BAD_REQUEST,
            format!("A goal is from $0.01 to {}.", dollars(GOAL_MAX)),
        );
    }
    let row: Option<(String, String, String)> = match sqlx::query_as(
        "SELECT material, color, asked_by FROM filament_requests WHERE id = ?",
    )
    .bind(id)
    .fetch_optional(&state.db)
    .await
    {
        Ok(r) => r,
        Err(e) => return unavailable(e),
    };
    let Some((material, color, asked_by)) = row else {
        return said(StatusCode::NOT_FOUND, "There's no such request.");
    };
    if let Some(i) = &item {
        let other: Option<(String, String)> = match sqlx::query_as(
            "SELECT color, material FROM filament_requests WHERE throne_item = ? AND id != ?",
        )
        .bind(i)
        .bind(id)
        .fetch_optional(&state.db)
        .await
        {
            Ok(o) => o,
            Err(e) => return unavailable(e),
        };
        if let Some((c, m)) = other {
            return said(
                StatusCode::CONFLICT,
                format!("That Throne item is linked to the request for {c} {m} already."),
            );
        }
    }
    let done = async {
        let mut tx = state.db.begin().await?;
        sqlx::query("UPDATE filament_requests SET throne_item = ?, goal_cents = ? WHERE id = ?")
            .bind(&item)
            .bind(goal)
            .bind(id)
            .execute(&mut *tx)
            .await?;
        let summary = match (&item, goal) {
            (Some(i), Some(g)) => format!(
                "{} linked {asked_by}'s request for {color} {material} to Throne's {i:?}, {}",
                me.name,
                dollars(g)
            ),
            (Some(i), None) => format!(
                "{} linked {asked_by}'s request for {color} {material} to Throne's {i:?}",
                me.name
            ),
            (None, _) => format!(
                "{} unlinked {asked_by}'s request for {color} {material} from Throne",
                me.name
            ),
        };
        audit::record(
            &mut tx,
            &Actor::user(me.id, &me.name),
            Event {
                kind: crate::api::AuditKind::RequestLinked,
                printer: None,
                subject: None,
                summary,
            },
        )
        .await?;
        tx.commit().await
    }
    .await;
    match done {
        Ok(()) => answer(&state.db, &me, id).await,
        Err(e) => unavailable(e),
    }
}

/// `POST /api/admin/requests/{id}/ordered` (#85): a fully chipped-in
/// request has been ordered. Recorded.
pub async fn ordered(
    State(state): State<AppState>,
    Extension(me): Extension<User>,
    Path(id): Path<i64>,
) -> Response {
    let row: Option<(String, String, Option<i64>, Option<i64>)> = match sqlx::query_as(
        "SELECT material, color, funded_at, ordered_at FROM filament_requests WHERE id = ?",
    )
    .bind(id)
    .fetch_optional(&state.db)
    .await
    {
        Ok(r) => r,
        Err(e) => return unavailable(e),
    };
    let Some((material, color, funded, already)) = row else {
        return said(StatusCode::NOT_FOUND, "There's no such request.");
    };
    if funded.is_none() {
        return said(
            StatusCode::CONFLICT,
            "It isn't fully chipped in yet: Throne says when it is.",
        );
    }
    if already.is_some() {
        return said(StatusCode::CONFLICT, "It's ordered already.");
    }
    let done = async {
        let mut tx = state.db.begin().await?;
        sqlx::query("UPDATE filament_requests SET ordered_at = ? WHERE id = ?")
            .bind(now())
            .bind(id)
            .execute(&mut *tx)
            .await?;
        audit::record(
            &mut tx,
            &Actor::user(me.id, &me.name),
            Event {
                kind: crate::api::AuditKind::RequestOrdered,
                printer: None,
                subject: None,
                summary: format!("{} ordered {color} {material}", me.name),
            },
        )
        .await?;
        tx.commit().await
    }
    .await;
    match done {
        Ok(()) => answer(&state.db, &me, id).await,
        Err(e) => unavailable(e),
    }
}

/// The most grams a delivery adds to a spool at once: 10 kg.
pub const MOST_GRAMS: i64 = 10_000;

/// `POST /api/admin/requests/{id}/received` (#85): an ordered request came,
/// as a spool on the shelf. An admin names the new spool, added in BAM!
/// already; or a spool already there, with the grams that came, which POP
/// adds to it in BAM!; or (#259), where `[filament] add_spools` is set, a
/// new one POP adds to BAM! itself, of the request's material and color.
/// Everyone backing the request is told (#70), once. Recorded.
pub async fn received(
    State(state): State<AppState>,
    Extension(me): Extension<User>,
    Path(id): Path<i64>,
    body: Result<Json<crate::api::Received>, JsonRejection>,
) -> Response {
    let Json(body) = match body {
        Ok(b) => b,
        Err(e) => return said(StatusCode::BAD_REQUEST, e.body_text()),
    };
    let row: Option<(String, String, Option<i64>, Option<i64>)> = match sqlx::query_as(
        "SELECT material, color, ordered_at, received_at FROM filament_requests WHERE id = ?",
    )
    .bind(id)
    .fetch_optional(&state.db)
    .await
    {
        Ok(r) => r,
        Err(e) => return unavailable(e),
    };
    let Some((material, color, ordered, already)) = row else {
        return said(StatusCode::NOT_FOUND, "There's no such request.");
    };
    if ordered.is_none() {
        return said(StatusCode::CONFLICT, "It hasn't been ordered yet.");
    }
    if already.is_some() {
        return said(StatusCode::CONFLICT, "It came already.");
    }
    if body.spool.is_some() == body.new.is_some() {
        return said(
            StatusCode::BAD_REQUEST,
            "Name the spool it came as, or a new spool to add.",
        );
    }
    if body.new.is_some() && body.grams.is_some() {
        return said(
            StatusCode::BAD_REQUEST,
            "A new spool's grams are its own: give no others.",
        );
    }
    if body.grams.is_some_and(|g| !(1..=MOST_GRAMS).contains(&g)) {
        return said(
            StatusCode::BAD_REQUEST,
            format!("A delivery is from 1 to {MOST_GRAMS} g."),
        );
    }
    let Some(source) = &state.filament else {
        return said(
            StatusCode::NOT_FOUND,
            "POP reads no filament: an admin sets [filament] (docs/integrations/bam.md#filament)",
        );
    };
    let spool = if let Some(new) = &body.new {
        match crate::filament::add(source, &material, &color, new).await {
            Ok(s) => s,
            Err((code, words)) => return said(code, words),
        }
    } else {
        let shelf = crate::filament::filament(&source.view.borrow(), &source.fields);
        let named = body.spool.as_deref().unwrap_or_default();
        let Some(spool) = shelf.spools.into_iter().find(|s| s.id == named) else {
            return said(
                StatusCode::NOT_FOUND,
                "There's no such spool on the shelf: add it in BAM! first.",
            );
        };
        spool
    };
    if let Some(g) = body.grams {
        let Some(bam) = &source.client else {
            return said(StatusCode::SERVICE_UNAVAILABLE, "POP can't reach BAM!.");
        };
        if let Err(e) = bam.give_back(&spool.id, g).await {
            return said(
                StatusCode::BAD_GATEWAY,
                format!("BAM! wasn't told, so nothing is marked as come: {e}"),
            );
        }
    }
    let at = now();
    let backers: Result<Vec<i64>, sqlx::Error> = async {
        let mut tx = state.db.begin().await?;
        sqlx::query(
            "UPDATE filament_requests SET received_at = ?, received_spool = ? WHERE id = ?",
        )
        .bind(at)
        .bind(&spool.id)
        .bind(id)
        .execute(&mut *tx)
        .await?;
        let backers: Vec<i64> = sqlx::query_scalar(
            "SELECT user_id FROM filament_request_supporters WHERE request_id = ? ORDER BY at",
        )
        .bind(id)
        .fetch_all(&mut *tx)
        .await?;
        if body.new.is_some() {
            audit::record(
                &mut tx,
                &Actor::user(me.id, &me.name),
                Event {
                    kind: crate::api::AuditKind::SpoolAdded,
                    printer: None,
                    subject: None,
                    summary: crate::filament::added_summary(&me.name, &spool),
                },
            )
            .await?;
        }
        let added = match (body.grams, &body.new) {
            (Some(g), _) => format!(", {g} g added to {:?}", spool.name),
            (None, Some(_)) => format!(" as {:?}, a new spool POP added", spool.name),
            (None, None) => format!(" as {:?}", spool.name),
        };
        audit::record(
            &mut tx,
            &Actor::user(me.id, &me.name),
            Event {
                kind: crate::api::AuditKind::RequestReceived,
                printer: None,
                subject: None,
                summary: format!("{} received {color} {material}{added}", me.name),
            },
        )
        .await?;
        tx.commit().await?;
        Ok(backers)
    }
    .await;
    let backers = match backers {
        Ok(b) => b,
        Err(e) => return unavailable(e),
    };
    if let Some(outbox) = &state.outbox {
        for user in backers {
            let m = crate::messages::Message {
                user_id: user,
                kind: "request.arrived",
                title: format!("{color} {material} is on the shelf"),
                body: Some(format!(
                    "The color you asked for came: {}, on the shelf now.",
                    spool.name
                )),
                high: false,
                dedupe_key: format!("request.arrived:{id}:{user}"),
            };
            if let Err(e) = outbox.send(m).await {
                tracing::error!("a backer of {color} {material} couldn't be told it came: {e}");
            }
        }
    }
    answer(&state.db, &me, id).await
}

/// `DELETE /api/requests/{id}`: withdraw a request, as the member who asked
/// for it while no one else backs it, or as an admin. An admin's is
/// recorded.
pub async fn withdraw(
    State(state): State<AppState>,
    Extension(me): Extension<User>,
    Path(id): Path<i64>,
) -> Response {
    let row: Option<(Option<i64>, String, String, String)> = match sqlx::query_as(
        "SELECT user_id, material, color, asked_by FROM filament_requests WHERE id = ?",
    )
    .bind(id)
    .fetch_optional(&state.db)
    .await
    {
        Ok(r) => r,
        Err(e) => return unavailable(e),
    };
    let Some((asker, material, color, asked_by)) = row else {
        return said(StatusCode::NOT_FOUND, "There's no such request.");
    };
    let admin = me.role == Role::Admin;
    if !admin {
        if asker != Some(me.id) {
            return said(
                StatusCode::FORBIDDEN,
                "Only the member who asked, or an admin, can withdraw a request.",
            );
        }
        let others: i64 = match sqlx::query_scalar(
            "SELECT count(*) FROM filament_request_supporters WHERE request_id = ? AND user_id != ?",
        )
        .bind(id)
        .bind(me.id)
        .fetch_one(&state.db)
        .await
        {
            Ok(n) => n,
            Err(e) => return unavailable(e),
        };
        if others > 0 {
            return said(
                StatusCode::CONFLICT,
                "Others back this request now, so an admin withdraws it.",
            );
        }
    }
    let gone = async {
        let mut tx = state.db.begin().await?;
        sqlx::query("DELETE FROM filament_requests WHERE id = ?")
            .bind(id)
            .execute(&mut *tx)
            .await?;
        if admin && asker != Some(me.id) {
            audit::record(
                &mut tx,
                &Actor::user(me.id, &me.name),
                Event {
                    kind: crate::api::AuditKind::RequestWithdrawn,
                    printer: None,
                    subject: None,
                    summary: format!(
                        "{} withdrew {asked_by}'s request for {color} {material}",
                        me.name
                    ),
                },
            )
            .await?;
        }
        tx.commit().await
    }
    .await;
    match gone {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(e) => unavailable(e),
    }
}
