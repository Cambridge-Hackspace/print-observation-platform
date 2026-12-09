//! Requesting a color (#81): members ask the space for a material in a
//! color, and back each other's asking.

use std::{net::SocketAddr, sync::Arc};

use ::tower::ServiceExt as _;
use axum::{
    Router,
    body::Body,
    extract::ConnectInfo,
    http::{Method, Request, StatusCode, header},
};
use http_body_util::BodyExt;
use pop_server::{
    AppState,
    api::Role,
    assets::Embedded,
    audit::Actor,
    config, db, router,
    users::{self, NewAccount},
};
use serde_json::{Value, json};
use sqlx::SqlitePool;

/// At the space, while a kiosk vouches for its network.
const LOCAL: &str = "192.168.1.20:5000";
const ONLINE: &str = "203.0.113.9:5000";

struct Pop {
    app: Router,
    db: SqlitePool,
    /// BAM!, serving a real BAM! v0.20.1's filament (#85).
    fake: pop_integrations::fakes::bam::FakeBam,
    grace: String,
    alan: String,
    ada: String,
    _dir: tempfile::TempDir,
}

async fn pop() -> Pop {
    pop_adding(false).await
}

/// POP, with `[filament] add_spools` as `adding` (#259).
async fn pop_adding(adding: bool) -> Pop {
    let dir = tempfile::tempdir().unwrap();
    let db = db::open(&dir.path().join("pop.db")).await.unwrap();
    let mut cookies = Vec::new();
    for (username, name, role) in [
        ("grace", "Grace Hopper", Role::Member),
        ("alan", "Alan Turing", Role::Member),
        ("ada", "Ada Lovelace", Role::Admin),
    ] {
        let u = users::create(
            &db,
            NewAccount {
                username,
                name,
                role,
                password: "a long enough password",
            },
            &Actor::command_line(),
        )
        .await
        .unwrap();
        cookies.push(format!(
            "pop_session={}",
            users::start_session(&db, &u, false).await.unwrap()
        ));
    }
    let fake = pop_integrations::fakes::bam::FakeBam::start(include_str!(
        "../../pop-integrations/tests/recordings/v0.20.1/filament.json"
    ))
    .await;
    let bam = || {
        pop_integrations::bam::Bam::new(fake.url(), pop_integrations::fakes::bam::TOKEN).unwrap()
    };
    let (view, _) = pop_integrations::sync::spawn_watch(
        bam(),
        pop_integrations::sync::Watch::filament(fake.id("filament")),
        pop_integrations::sync::Options {
            first_retry: std::time::Duration::from_millis(50),
            ..Default::default()
        },
    );
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(5);
    while view.borrow().reads == 0 {
        assert!(
            tokio::time::Instant::now() < deadline,
            "the filament never read"
        );
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    // Messages are kept to be handed over; nothing hands them over here.
    let outbox = pop_server::messages::Messages::email(
        db.clone(),
        pop_server::messages::Mailer::new(&config::Email {
            host: "127.0.0.1".into(),
            port: 1,
            security: config::EmailSecurity::None,
            username: String::new(),
            password: String::new(),
            from: "POP <pop@example.org>".into(),
        })
        .unwrap(),
        "https://pop.example.org/",
    );
    let state = AppState::new(db.clone(), Arc::new(Embedded))
        .with_access(config::Access {
            local_networks: vec!["192.168.1.0/24".parse().unwrap()],
            trusted_proxies: vec![],
        })
        .with_filament(pop_server::filament::FilamentSource {
            view,
            fields: config::FilamentFields::default(),
            client: Some(bam()),
            category: fake.id("filament").to_owned(),
            adding,
        })
        .with_outbox(outbox);
    state.kiosks.saw_at(
        1,
        "192.168.1.10".parse().unwrap(),
        std::time::Instant::now(),
    );
    let ada = cookies.pop().unwrap();
    let alan = cookies.pop().unwrap();
    let grace = cookies.pop().unwrap();
    Pop {
        app: router(state),
        db,
        fake,
        grace,
        alan,
        ada,
        _dir: dir,
    }
}

impl Pop {
    async fn send(
        &self,
        method: Method,
        uri: &str,
        from: &str,
        cookie: Option<&str>,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let mut req = Request::builder().method(method).uri(uri);
        if let Some(c) = cookie {
            req = req.header(header::COOKIE, c);
        }
        let mut req = match body {
            Some(b) => req
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(b.to_string())),
            None => req.body(Body::empty()),
        }
        .unwrap();
        req.extensions_mut()
            .insert(ConnectInfo(from.parse::<SocketAddr>().unwrap()));
        let res = self.app.clone().oneshot(req).await.unwrap();
        let code = res.status();
        let bytes = res.into_body().collect().await.unwrap().to_bytes();
        (code, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
    }

    async fn ask(&self, who: &str, body: Value) -> (StatusCode, Value) {
        self.send(Method::POST, "/api/requests", ONLINE, Some(who), Some(body))
            .await
    }

    async fn list(&self, who: Option<&str>) -> Vec<Value> {
        let (code, body) = self
            .send(Method::GET, "/api/requests", LOCAL, who, None)
            .await;
        assert_eq!(code, StatusCode::OK, "{body}");
        body.as_array().unwrap().clone()
    }

    async fn audit(&self) -> Vec<String> {
        sqlx::query_scalar("SELECT summary FROM audit WHERE kind = 'request_withdrawn' ORDER BY id")
            .fetch_all(&self.db)
            .await
            .unwrap()
    }
}

#[tokio::test]
async fn a_member_asks_for_a_color_and_others_back_it() {
    let pop = pop().await;
    let (code, r) = pop
        .ask(
            &pop.grace,
            json!({"material": " PLA ", "color": "Silk   copper", "note": "  For the lamps.  "}),
        )
        .await;
    assert_eq!(code, StatusCode::CREATED, "{r}");
    assert_eq!(
        (&r["material"], &r["color"], &r["note"], &r["asked_by"]),
        (
            &json!("PLA"),
            &json!("Silk copper"),
            &json!("For the lamps."),
            &json!("Grace Hopper")
        )
    );
    assert_eq!(r["supporters"], json!(["Grace Hopper"]));
    assert_eq!(r["mine"], true);
    let id = r["id"].as_i64().unwrap();

    // Alan sees it, not his; backs it; then it is his too.
    let seen = pop.list(Some(&pop.alan)).await;
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0]["mine"], false);
    let (code, r) = pop
        .send(
            Method::POST,
            &format!("/api/requests/{id}/support"),
            ONLINE,
            Some(&pop.alan),
            Some(json!({})),
        )
        .await;
    assert_eq!(code, StatusCode::OK, "{r}");
    assert_eq!(r["supporters"], json!(["Grace Hopper", "Alan Turing"]));
    assert_eq!(r["mine"], true);

    // Asking for the same, however it is written, backs that one: once.
    let (code, r) = pop
        .ask(
            &pop.alan,
            json!({"material": "pla", "color": "SILK COPPER"}),
        )
        .await;
    assert_eq!(code, StatusCode::OK, "{r}");
    assert_eq!(r["id"], id);
    assert_eq!(r["supporters"], json!(["Grace Hopper", "Alan Turing"]));
    assert_eq!(pop.list(None).await.len(), 1);

    // Stops backing it.
    let (code, r) = pop
        .send(
            Method::DELETE,
            &format!("/api/requests/{id}/support"),
            ONLINE,
            Some(&pop.alan),
            Some(json!({})),
        )
        .await;
    assert_eq!(code, StatusCode::OK, "{r}");
    assert_eq!(r["supporters"], json!(["Grace Hopper"]));
    assert_eq!(r["mine"], false);
    // The asker can't: she withdraws it instead.
    let (code, r) = pop
        .send(
            Method::DELETE,
            &format!("/api/requests/{id}/support"),
            ONLINE,
            Some(&pop.grace),
            Some(json!({})),
        )
        .await;
    assert_eq!(code, StatusCode::CONFLICT, "{r}");

    // Newest first; and seen at the space signed out, as no one's.
    pop.ask(&pop.alan, json!({"material": "PETG", "color": "Mint"}))
        .await;
    let all = pop.list(None).await;
    let colors: Vec<&str> = all.iter().map(|r| r["color"].as_str().unwrap()).collect();
    assert_eq!(colors, ["Mint", "Silk copper"]);
    assert!(all.iter().all(|r| r["mine"] == false));
    // A stranger online sees nothing.
    let (code, _) = pop
        .send(Method::GET, "/api/requests", ONLINE, None, None)
        .await;
    assert_eq!(code, StatusCode::UNAUTHORIZED);
    // Nor backs or asks.
    let (code, _) = pop
        .send(
            Method::POST,
            &format!("/api/requests/{id}/support"),
            ONLINE,
            None,
            Some(json!({})),
        )
        .await;
    assert_eq!(code, StatusCode::UNAUTHORIZED);
    let (code, _) = pop
        .send(
            Method::POST,
            "/api/requests",
            LOCAL,
            None,
            Some(json!({"material": "PLA", "color": "Red"})),
        )
        .await;
    assert_eq!(code, StatusCode::UNAUTHORIZED);
    assert_eq!(pop.list(None).await.len(), 2);
}

#[tokio::test]
async fn a_request_says_what_it_is_or_is_refused() {
    let pop = pop().await;
    let long = |n: usize| "x".repeat(n);
    for body in [
        json!({"material": "", "color": "Red"}),
        json!({"material": "PLA", "color": "   "}),
        json!({"material": long(41), "color": "Red"}),
        json!({"material": "PLA", "color": long(61)}),
        json!({"material": "PLA", "color": "Red", "note": long(281)}),
        json!({"color": "Red"}),
        json!({"material": 5, "color": "Red"}),
    ] {
        let (code, said) = pop.ask(&pop.grace, body.clone()).await;
        assert_eq!(code, StatusCode::BAD_REQUEST, "{body}: {said}");
    }
    assert!(pop.list(None).await.is_empty());
    // At the limits, it is taken.
    let (code, said) = pop
        .ask(
            &pop.grace,
            json!({"material": long(40), "color": long(60), "note": long(280)}),
        )
        .await;
    assert_eq!(code, StatusCode::CREATED, "{said}");
    // Backing what isn't there.
    let (code, _) = pop
        .send(
            Method::POST,
            "/api/requests/999/support",
            ONLINE,
            Some(&pop.alan),
            Some(json!({})),
        )
        .await;
    assert_eq!(code, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_member_withdraws_their_own_request_while_no_one_else_backs_it() {
    let pop = pop().await;
    let (_, r) = pop
        .ask(&pop.grace, json!({"material": "PLA", "color": "Coral"}))
        .await;
    let id = r["id"].as_i64().unwrap();
    let withdraw = |who: String| {
        let pop = &pop;
        async move {
            pop.send(
                Method::DELETE,
                &format!("/api/requests/{id}"),
                ONLINE,
                Some(&who),
                Some(json!({})),
            )
            .await
            .0
        }
    };
    // Not Alan's to withdraw.
    assert_eq!(withdraw(pop.alan.clone()).await, StatusCode::FORBIDDEN);
    // Backed by Alan, it's no longer Grace's alone.
    pop.send(
        Method::POST,
        &format!("/api/requests/{id}/support"),
        ONLINE,
        Some(&pop.alan),
        Some(json!({})),
    )
    .await;
    assert_eq!(withdraw(pop.grace.clone()).await, StatusCode::CONFLICT);
    pop.send(
        Method::DELETE,
        &format!("/api/requests/{id}/support"),
        ONLINE,
        Some(&pop.alan),
        Some(json!({})),
    )
    .await;
    assert_eq!(withdraw(pop.grace.clone()).await, StatusCode::NO_CONTENT);
    assert!(pop.list(None).await.is_empty());
    let left: i64 = sqlx::query_scalar("SELECT count(*) FROM filament_request_supporters")
        .fetch_one(&pop.db)
        .await
        .unwrap();
    assert_eq!(left, 0, "its backing goes with it");
    assert!(pop.audit().await.is_empty(), "hers to withdraw");
    assert_eq!(withdraw(pop.grace.clone()).await, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn an_admin_withdraws_any_request_and_it_is_recorded() {
    let pop = pop().await;
    let (_, r) = pop
        .ask(&pop.grace, json!({"material": "PLA", "color": "Coral"}))
        .await;
    let id = r["id"].as_i64().unwrap();
    pop.send(
        Method::POST,
        &format!("/api/requests/{id}/support"),
        ONLINE,
        Some(&pop.alan),
        Some(json!({})),
    )
    .await;
    let (code, said) = pop
        .send(
            Method::DELETE,
            &format!("/api/requests/{id}"),
            ONLINE,
            Some(&pop.ada),
            Some(json!({})),
        )
        .await;
    assert_eq!(code, StatusCode::NO_CONTENT, "{said}");
    assert!(pop.list(None).await.is_empty());
    assert_eq!(
        pop.audit().await,
        ["Ada Lovelace withdrew Grace Hopper's request for Coral PLA"]
    );
    // Her own, she withdraws as anyone does: nothing to record.
    let (_, r) = pop
        .ask(&pop.ada, json!({"material": "ASA", "color": "Black"}))
        .await;
    let (code, _) = pop
        .send(
            Method::DELETE,
            &format!("/api/requests/{}", r["id"]),
            ONLINE,
            Some(&pop.ada),
            Some(json!({})),
        )
        .await;
    assert_eq!(code, StatusCode::NO_CONTENT);
    assert_eq!(pop.audit().await.len(), 1);
}

// ---- linking a request to the Throne wishlist (#82) ---------------------------

#[tokio::test]
async fn an_admin_links_a_request_to_its_throne_item_and_it_is_recorded() {
    let pop = pop().await;
    let (_, r) = pop
        .ask(&pop.grace, json!({"material": "PLA", "color": "Coral"}))
        .await;
    let coral = r["id"].as_i64().unwrap();
    let (_, r) = pop
        .ask(&pop.alan, json!({"material": "PETG", "color": "Mint"}))
        .await;
    let mint = r["id"].as_i64().unwrap();
    let link = |id: i64, who: String, body: Value| {
        let pop = &pop;
        async move {
            pop.send(
                Method::PUT,
                &format!("/api/admin/requests/{id}/throne"),
                ONLINE,
                Some(&who),
                Some(body),
            )
            .await
        }
    };
    let audit = || async {
        sqlx::query_scalar::<_, String>(
            "SELECT summary FROM audit WHERE kind = 'request_linked' ORDER BY id",
        )
        .fetch_all(&pop.db)
        .await
        .unwrap()
    };

    // Not a member's to link.
    let (code, _) = link(coral, pop.grace.clone(), json!({"item": "Coral"})).await;
    assert_eq!(code, StatusCode::FORBIDDEN);

    let (code, r) = link(
        coral,
        pop.ada.clone(),
        json!({"item": "  Polymaker Coral PLA 1 kg  ", "goal_cents": 2200}),
    )
    .await;
    assert_eq!(code, StatusCode::OK, "{r}");
    assert_eq!(r["throne_item"], "Polymaker Coral PLA 1 kg");
    assert_eq!(r["goal_cents"], 2200);
    // Everyone sees it linked.
    let seen = pop.list(None).await;
    let c = seen.iter().find(|x| x["id"] == coral).unwrap();
    assert_eq!(c["throne_item"], "Polymaker Coral PLA 1 kg");
    let m = seen.iter().find(|x| x["id"] == mint).unwrap();
    assert_eq!(
        (m["throne_item"].clone(), m["goal_cents"].clone()),
        (Value::Null, Value::Null)
    );

    // One request per item: the name is all Throne's webhooks give.
    let (code, r) = link(
        mint,
        pop.ada.clone(),
        json!({"item": "Polymaker Coral PLA 1 kg"}),
    )
    .await;
    assert_eq!(code, StatusCode::CONFLICT, "{r}");
    assert_eq!(
        r["error"],
        "That Throne item is linked to the request for Coral PLA already."
    );
    // Its own again is fine, with no goal.
    let (code, r) = link(
        coral,
        pop.ada.clone(),
        json!({"item": "Polymaker Coral PLA 1 kg"}),
    )
    .await;
    assert_eq!(code, StatusCode::OK, "{r}");
    assert_eq!(r["goal_cents"], Value::Null);

    // What isn't a link.
    for body in [
        json!({"item": "x".repeat(201)}),
        json!({"item": "Coral", "goal_cents": 0}),
        json!({"item": "Coral", "goal_cents": 1_000_001}),
        json!({"item": 5}),
    ] {
        let (code, r) = link(mint, pop.ada.clone(), body.clone()).await;
        assert_eq!(code, StatusCode::BAD_REQUEST, "{body}: {r}");
    }
    let (code, _) = link(999, pop.ada.clone(), json!({"item": "Coral"})).await;
    assert_eq!(code, StatusCode::NOT_FOUND);

    // Unlinked, its goal goes too.
    let (code, r) = link(
        coral,
        pop.ada.clone(),
        json!({"item": "  ", "goal_cents": 500}),
    )
    .await;
    assert_eq!(code, StatusCode::OK, "{r}");
    assert_eq!(
        (r["throne_item"].clone(), r["goal_cents"].clone()),
        (Value::Null, Value::Null)
    );
    // And the item is free for another.
    let (code, _) = link(
        mint,
        pop.ada.clone(),
        json!({"item": "Polymaker Coral PLA 1 kg"}),
    )
    .await;
    assert_eq!(code, StatusCode::OK);

    assert_eq!(
        audit().await,
        [
            "Ada Lovelace linked Grace Hopper's request for Coral PLA to Throne's \"Polymaker Coral PLA 1 kg\", $22.00",
            "Ada Lovelace linked Grace Hopper's request for Coral PLA to Throne's \"Polymaker Coral PLA 1 kg\"",
            "Ada Lovelace unlinked Grace Hopper's request for Coral PLA from Throne",
            "Ada Lovelace linked Alan Turing's request for Mint PETG to Throne's \"Polymaker Coral PLA 1 kg\"",
        ]
    );
}

#[test]
fn money_reads_as_dollars_and_cents() {
    use pop_server::requests::dollars;
    assert_eq!(dollars(0), "$0.00");
    assert_eq!(dollars(5), "$0.05");
    assert_eq!(dollars(2200), "$22.00");
    assert_eq!(dollars(1099), "$10.99");
    assert_eq!(dollars(1_000_000), "$10000.00");
}

// ---- from funded to on the shelf (#85) -------------------------------------------

#[tokio::test]
async fn a_funded_request_is_ordered_and_received_and_its_backers_are_told() {
    let pop = pop().await;
    let (_, r) = pop
        .ask(&pop.grace, json!({"material": "PLA", "color": "Coral"}))
        .await;
    let id = r["id"].as_i64().unwrap();
    pop.send(
        Method::POST,
        &format!("/api/requests/{id}/support"),
        ONLINE,
        Some(&pop.alan),
        Some(json!({})),
    )
    .await;
    let admin = |path: String, body: Value| {
        let pop = &pop;
        async move {
            pop.send(Method::POST, &path, ONLINE, Some(&pop.ada), Some(body))
                .await
        }
    };
    let ordered = format!("/api/admin/requests/{id}/ordered");
    let received = format!("/api/admin/requests/{id}/received");
    let coral = pop.fake.id("coral").to_owned();

    // Not before it is chipped in, and not before it is ordered.
    let (code, r) = admin(ordered.clone(), json!({})).await;
    assert_eq!(code, StatusCode::CONFLICT, "{r}");
    let (code, r) = admin(received.clone(), json!({"spool": coral})).await;
    assert_eq!(code, StatusCode::CONFLICT, "{r}");
    // Throne says it's funded (#83).
    sqlx::query("UPDATE filament_requests SET funded_at = 5, raised_cents = 2200 WHERE id = ?")
        .bind(id)
        .execute(&pop.db)
        .await
        .unwrap();
    // Not a member's to say.
    let (code, _) = pop
        .send(
            Method::POST,
            &ordered,
            ONLINE,
            Some(&pop.grace),
            Some(json!({})),
        )
        .await;
    assert_eq!(code, StatusCode::FORBIDDEN);
    let (code, r) = admin(ordered.clone(), json!({})).await;
    assert_eq!(code, StatusCode::OK, "{r}");
    assert!(r["ordered_at"].as_i64().is_some(), "{r}");
    assert_eq!(r["received_at"], Value::Null);
    let (code, _) = admin(ordered.clone(), json!({})).await;
    assert_eq!(code, StatusCode::CONFLICT, "once");

    // It came, as a spool on the shelf; one that isn't, isn't.
    let (code, _) = admin(received.clone(), json!({"spool": "no-such-spool"})).await;
    assert_eq!(code, StatusCode::NOT_FOUND);
    let (code, _) = admin(received.clone(), json!({"spool": pop.fake.id("holder")})).await;
    assert_eq!(code, StatusCode::NOT_FOUND, "a spool holder is no spool");
    assert!(pop.told().await.is_empty());
    let (code, r) = admin(received.clone(), json!({"spool": coral})).await;
    assert_eq!(code, StatusCode::OK, "{r}");
    assert!(r["received_at"].as_i64().is_some());
    // The admin added it to BAM!: POP changes nothing there.
    assert_eq!(pop.fake.stock(&coral), Some(680));
    // Both backers are told, once each.
    let told = pop.told().await;
    assert_eq!(told.len(), 2, "{told:?}");
    for (kind, title, body) in &told {
        assert_eq!(kind, "request.arrived");
        assert_eq!(title, "Coral PLA is on the shelf");
        assert_eq!(
            body,
            "The color you asked for came: PLA Coral, on the shelf now."
        );
    }
    let (code, _) = admin(received.clone(), json!({"spool": coral})).await;
    assert_eq!(code, StatusCode::CONFLICT, "once");
    assert_eq!(pop.told().await.len(), 2);
    // Seen by everyone as come.
    let seen = pop.list(None).await;
    assert!(seen[0]["received_at"].as_i64().is_some());

    let audit: Vec<String> = sqlx::query_scalar(
        "SELECT summary FROM audit WHERE kind IN ('request_ordered', 'request_received') ORDER BY id",
    )
    .fetch_all(&pop.db)
    .await
    .unwrap();
    assert_eq!(
        audit,
        [
            "Ada Lovelace ordered Coral PLA",
            "Ada Lovelace received Coral PLA as \"PLA Coral\""
        ]
    );
}

#[tokio::test]
async fn a_delivery_to_a_spool_already_there_adds_its_grams_in_bam() {
    let pop = pop().await;
    let (_, r) = pop
        .ask(&pop.grace, json!({"material": "PLA", "color": "Black"}))
        .await;
    let id = r["id"].as_i64().unwrap();
    sqlx::query("UPDATE filament_requests SET funded_at = 5, ordered_at = 6 WHERE id = ?")
        .bind(id)
        .execute(&pop.db)
        .await
        .unwrap();
    let black = pop.fake.id("black_1").to_owned();
    let received = format!("/api/admin/requests/{id}/received");
    let post = |body: Value| {
        let pop = &pop;
        let received = &received;
        async move {
            pop.send(Method::POST, received, ONLINE, Some(&pop.ada), Some(body))
                .await
        }
    };
    for grams in [0, -5, 10_001] {
        let (code, r) = post(json!({"spool": black, "grams": grams})).await;
        assert_eq!(code, StatusCode::BAD_REQUEST, "{grams}: {r}");
    }
    // BAM! won't take it: nothing is marked as come, and no one is told.
    pop.fake.forbid_stock(true);
    let (code, r) = post(json!({"spool": black, "grams": 1000})).await;
    assert_eq!(code, StatusCode::BAD_GATEWAY, "{r}");
    assert_eq!(pop.fake.stock(&black), Some(1000));
    assert!(pop.told().await.is_empty());
    assert_eq!(pop.list(None).await[0]["received_at"], Value::Null);
    pop.fake.forbid_stock(false);
    let (code, r) = post(json!({"spool": black, "grams": 1000})).await;
    assert_eq!(code, StatusCode::OK, "{r}");
    assert_eq!(pop.fake.stock(&black), Some(2000));
    assert_eq!(pop.told().await.len(), 1);
    let audit: Vec<String> =
        sqlx::query_scalar("SELECT summary FROM audit WHERE kind = 'request_received'")
            .fetch_all(&pop.db)
            .await
            .unwrap();
    assert_eq!(
        audit,
        ["Ada Lovelace received Black PLA, 1000 g added to \"PLA Black 1\""]
    );
}

// ---- a request that comes as a spool POP adds to BAM! (#259) --------------------

const ADD: &str = include_str!("../../pop-integrations/tests/recordings/v0.20.1/add_spool.json");

/// An ordered request for `color` `material`, by Grace, backed by Alan.
async fn ordered(pop: &Pop, material: &str, color: &str) -> String {
    let (_, r) = pop
        .ask(&pop.grace, json!({"material": material, "color": color}))
        .await;
    let id = r["id"].as_i64().unwrap();
    pop.send(
        Method::POST,
        &format!("/api/requests/{id}/support"),
        ONLINE,
        Some(&pop.alan),
        Some(json!({})),
    )
    .await;
    sqlx::query("UPDATE filament_requests SET funded_at = 5, ordered_at = 6 WHERE id = ?")
        .bind(id)
        .execute(&pop.db)
        .await
        .unwrap();
    format!("/api/admin/requests/{id}/received")
}

/// The filament tree POP's token may add to, with the material required,
/// as the add recording's BAM! had it.
fn let_add(pop: &Pop) {
    let tree: Vec<&str> = ["filament", "pla", "petg", "silk"]
        .iter()
        .map(|n| pop.fake.id(n))
        .collect();
    pop.fake.let_add(ADD, &tree, &["material"]);
}

fn teal() -> Value {
    json!({"name": "PLA Teal 1", "brand": "Polymaker", "bought": "communal",
           "swatch": "#008080", "tare": 250, "grams": 1000})
}

/// Whether POP asked BAM! to add anything.
fn asked_to_add(pop: &Pop) -> bool {
    pop.fake
        .requests()
        .iter()
        .any(|r| r == "POST /api/v1/assets")
}

#[tokio::test]
async fn a_request_comes_as_a_new_spool_pop_adds_to_bam() {
    let pop = pop_adding(true).await;
    let_add(&pop);
    let received = ordered(&pop, "PLA", "Teal").await;
    let (code, r) = pop
        .send(
            Method::POST,
            &received,
            ONLINE,
            Some(&pop.ada),
            Some(json!({"new": teal()})),
        )
        .await;
    assert_eq!(code, StatusCode::OK, "{r}");
    assert!(r["received_at"].as_i64().is_some(), "{r}");
    // In BAM!: in the PLA subcategory, with the request's material and
    // color, what was typed, and its grams.
    let bam = pop_integrations::bam::Bam::new(pop.fake.url(), pop_integrations::fakes::bam::TOKEN)
        .unwrap();
    let pla = bam.assets(pop.fake.id("pla"), false).await.unwrap();
    let added = pla
        .iter()
        .find(|a| a.asset.name == "PLA Teal 1")
        .expect("added to PLA");
    let want: std::collections::HashMap<String, String> = [
        ("material", "PLA"),
        ("color", "Teal"),
        ("brand", "Polymaker"),
        ("bought", "communal"),
        ("swatch", "#008080"),
        ("tare", "250"),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_owned(), v.to_owned()))
    .collect();
    assert_eq!(added.field_values, want);
    let stock = added.asset.stock.as_ref().unwrap();
    assert_eq!((stock.quantity, stock.unit.as_str()), (1000, "g"));
    // Both backers are told, of the spool by its name.
    let told = pop.told().await;
    assert_eq!(told.len(), 2, "{told:?}");
    assert_eq!(
        told[0].2,
        "The color you asked for came: PLA Teal 1, on the shelf now."
    );
    let audit: Vec<(String, String)> = sqlx::query_as(
        "SELECT kind, summary FROM audit WHERE kind IN ('spool_added', 'request_received') ORDER BY id",
    )
    .fetch_all(&pop.db)
    .await
    .unwrap();
    assert_eq!(
        audit,
        [
            (
                "spool_added".to_owned(),
                "Ada Lovelace added \"PLA Teal 1\" to BAM!, 1000 g of Teal PLA".to_owned()
            ),
            (
                "request_received".to_owned(),
                "Ada Lovelace received Teal PLA as \"PLA Teal 1\", a new spool POP added"
                    .to_owned()
            ),
        ]
    );
    // Once.
    let (code, _) = pop
        .send(
            Method::POST,
            &received,
            ONLINE,
            Some(&pop.ada),
            Some(json!({"new": teal()})),
        )
        .await;
    assert_eq!(code, StatusCode::CONFLICT);
    assert_eq!(
        bam.assets(pop.fake.id("pla"), false).await.unwrap().len(),
        pla.len()
    );
}

#[tokio::test]
async fn a_new_spool_is_refused_before_bam_is_asked_when_it_cannot_be_one() {
    let pop = pop_adding(true).await;
    let_add(&pop);
    let received = ordered(&pop, "PLA", "Teal").await;
    let coral = pop.fake.id("coral").to_owned();
    let with = |f: &dyn Fn(&mut Value)| {
        let mut t = teal();
        f(&mut t);
        json!({"new": t})
    };
    for (why, body) in [
        ("both", json!({"spool": coral, "new": teal()})),
        ("neither", json!({})),
        ("grams beside a new one", json!({"new": teal(), "grams": 5})),
        ("no name", with(&|t| t["name"] = json!("  "))),
        ("no grams", with(&|t| t["grams"] = json!(0))),
        ("too many grams", with(&|t| t["grams"] = json!(10_001))),
        ("a tare below nothing", with(&|t| t["tare"] = json!(-1))),
        (
            "a swatch that is no color",
            with(&|t| t["swatch"] = json!("teal")),
        ),
    ] {
        let (code, r) = pop
            .send(Method::POST, &received, ONLINE, Some(&pop.ada), Some(body))
            .await;
        assert_eq!(code, StatusCode::BAD_REQUEST, "{why}: {r}");
    }
    assert!(!asked_to_add(&pop));
    assert!(pop.told().await.is_empty());
    assert_eq!(pop.list(None).await[0]["received_at"], Value::Null);
}

#[tokio::test]
async fn a_new_spool_waits_for_an_admin_to_let_pop_add_them() {
    // Off: today's flow, and the refusal says how to turn it on.
    let pop = pop_adding(false).await;
    let_add(&pop);
    let received = ordered(&pop, "PLA", "Teal").await;
    let (code, r) = pop
        .send(
            Method::POST,
            &received,
            ONLINE,
            Some(&pop.ada),
            Some(json!({"new": teal()})),
        )
        .await;
    assert_eq!(code, StatusCode::CONFLICT, "{r}");
    assert!(r["error"].as_str().unwrap().contains("add_spools"), "{r}");
    assert!(!asked_to_add(&pop));
    // On, but BAM!'s token may not add: BAM!'s refusal, and what the role
    // needs. Nothing is marked as come, and no one is told.
    let pop = pop_adding(true).await;
    let received = ordered(&pop, "PLA", "Teal").await;
    let (code, r) = pop
        .send(
            Method::POST,
            &received,
            ONLINE,
            Some(&pop.ada),
            Some(json!({"new": teal()})),
        )
        .await;
    assert_eq!(code, StatusCode::BAD_GATEWAY, "{r}");
    let e = r["error"].as_str().unwrap();
    assert!(
        e.contains("insufficient permissions") && e.contains("assets.write"),
        "{r}"
    );
    assert!(asked_to_add(&pop));
    assert!(pop.told().await.is_empty());
    assert_eq!(pop.list(None).await[0]["received_at"], Value::Null);
}

impl Pop {
    /// The messages kept to be handed over: kind, title, body.
    async fn told(&self) -> Vec<(String, String, String)> {
        sqlx::query_as("SELECT kind, title, body FROM messages ORDER BY id")
            .fetch_all(&self.db)
            .await
            .unwrap()
    }
}

// ---- the wishlist the tower shows (#57) ------------------------------------------

#[tokio::test]
async fn the_wishlist_is_shown_where_pop_knows_it() {
    let pop = pop().await;
    let (code, body) = pop
        .send(Method::GET, "/api/wishlist", LOCAL, None, None)
        .await;
    assert_eq!(code, StatusCode::OK, "{body}");
    assert_eq!(body, json!({"url": null}));
    // As the configuration gives it unset: empty, which is none.
    let empty = AppState::new(pop.db.clone(), Arc::new(Embedded)).with_wishlist("");
    assert_eq!(empty.wishlist, None);
    let dir = tempfile::tempdir().unwrap();
    let db = db::open(&dir.path().join("pop.db")).await.unwrap();
    let state = AppState::new(db, Arc::new(Embedded))
        .with_access(config::Access {
            local_networks: vec!["192.168.1.0/24".parse().unwrap()],
            trusted_proxies: vec![],
        })
        .with_wishlist("https://throne.com/cambridgehackspace");
    state.kiosks.saw_at(
        1,
        "192.168.1.10".parse().unwrap(),
        std::time::Instant::now(),
    );
    let app = router(state);
    let mut req = Request::builder()
        .uri("/api/wishlist")
        .body(Body::empty())
        .unwrap();
    req.extensions_mut()
        .insert(ConnectInfo(LOCAL.parse::<SocketAddr>().unwrap()));
    let res = app.clone().oneshot(req).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    let body: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(
        body,
        json!({"url": "https://throne.com/cambridgehackspace"})
    );
    // A stranger online isn't shown it.
    let mut req = Request::builder()
        .uri("/api/wishlist")
        .body(Body::empty())
        .unwrap();
    req.extensions_mut()
        .insert(ConnectInfo(ONLINE.parse::<SocketAddr>().unwrap()));
    assert_eq!(
        app.oneshot(req).await.unwrap().status(),
        StatusCode::UNAUTHORIZED
    );
}

#[test]
fn a_wishlist_is_an_https_address() {
    for bad in ["throne.com/x", "http://throne.com/x", "https://"] {
        let e = config::Config::load(None, |k| match k {
            "POP_THRONE_WISHLIST_URL" => Some(bad.into()),
            _ => None,
        })
        .unwrap_err();
        assert_eq!(e.key, "throne.wishlist_url", "{bad}");
    }
    let c = config::Config::load(None, |k| match k {
        "POP_THRONE_WISHLIST_URL" => Some("https://throne.com/x".into()),
        _ => None,
    })
    .unwrap();
    assert_eq!(c.throne.wishlist_url, "https://throne.com/x");
}
