//! Web push (#70): a personal message, on the phone of a member who asked
//! for alerts there. Offered whichever way messages otherwise go, CS:S's
//! relay or POP's own email, and opt-in per device.
//!
//! A phone that allows alerts gives POP its push subscription: the push
//! service's address for it, and its keys. POP encrypts each message for
//! it (RFC 8291) and posts it to that address, signed as POP (VAPID, RFC
//! 8292). The push service can read neither the message nor who it's for.
//!
//! POP posts only to the push services browsers use ([`PUSH_SERVICES`]):
//! the address comes from a member's phone, and POP must not be made to
//! post anywhere else, its own network least of all.
//!
//! Best effort: a push that fails is logged, not tried again, and one the
//! push service says has gone (404, 410) is forgotten.

use aws_lc_rs::{
    aead::{AES_128_GCM, Aad, LessSafeKey, Nonce, UnboundKey},
    agreement::{self, ECDH_P256, PrivateKey, UnparsedPublicKey},
    hkdf::{HKDF_SHA256, KeyType, Prk, Salt},
    rand::SystemRandom,
    signature::{ECDSA_P256_SHA256_FIXED_SIGNING, EcdsaKeyPair, KeyPair},
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};

/// The push services browsers subscribe through, by origin: Chrome's and
/// Edge's (FCM, WNS), Firefox's, and Safari's.
pub const PUSH_SERVICES: &[&str] = &[
    "https://fcm.googleapis.com",
    "https://updates.push.services.mozilla.com",
    "https://web.push.apple.com",
    "https://*.notify.windows.com",
];

/// Whether `endpoint` is at one of `allowed`'s origins: exactly, or, for an
/// origin written `https://*.host`, any host under it.
pub fn allowed(endpoint: &str, allowed: &[&str]) -> bool {
    let Ok(url) = reqwest::Url::parse(endpoint) else {
        return false;
    };
    let Some(host) = url.host_str() else {
        return false;
    };
    // By its host, not its text: `https://fcm.googleapis.com@elsewhere` is
    // elsewhere.
    let origin = match url.port() {
        Some(p) => format!("{}://{host}:{p}", url.scheme()),
        None => format!("{}://{host}", url.scheme()),
    };
    allowed.iter().any(|a| match a.split_once("://*.") {
        Some((scheme, suffix)) => {
            url.scheme() == scheme
                && url.port().is_none()
                && host.len() > suffix.len()
                && host.ends_with(suffix)
                && host.as_bytes()[host.len() - suffix.len() - 1] == b'.'
        }
        None => origin == *a,
    })
}

/// POP's own key for signing what it pushes (VAPID), kept in its database.
pub struct Vapid {
    key: EcdsaKeyPair,
}

impl Vapid {
    /// A new key, and its PKCS#8 form to keep.
    pub fn generate() -> (Self, Vec<u8>) {
        let pkcs8 =
            EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &SystemRandom::new())
                .expect("a P-256 key");
        let bytes = pkcs8.as_ref().to_vec();
        (Self::from_pkcs8(&bytes).expect("the key just made"), bytes)
    }

    pub fn from_pkcs8(pkcs8: &[u8]) -> Result<Self, String> {
        EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, pkcs8)
            .map(|key| Self { key })
            .map_err(|e| format!("POP's push key: {e}"))
    }

    /// Its public key as a browser asks for it (`applicationServerKey`):
    /// uncompressed P-256, base64url.
    pub fn public_key(&self) -> String {
        URL_SAFE_NO_PAD.encode(self.key.public_key().as_ref())
    }

    /// The `Authorization` for pushing to `endpoint`, good for twelve hours
    /// from `now`; `contact` is how the push service reaches whoever runs
    /// POP (`mailto:` or `https:`).
    pub fn authorization(&self, endpoint: &str, contact: &str, now: i64) -> Result<String, String> {
        let url = reqwest::Url::parse(endpoint).map_err(|e| e.to_string())?;
        let aud = url.origin().ascii_serialization();
        let header = URL_SAFE_NO_PAD.encode(br#"{"typ":"JWT","alg":"ES256"}"#);
        let claims = URL_SAFE_NO_PAD.encode(
            serde_json::json!({ "aud": aud, "exp": now + 12 * 3600, "sub": contact }).to_string(),
        );
        let signing = format!("{header}.{claims}");
        let sig = self
            .key
            .sign(&SystemRandom::new(), signing.as_bytes())
            .map_err(|e| e.to_string())?;
        Ok(format!(
            "vapid t={signing}.{}, k={}",
            URL_SAFE_NO_PAD.encode(sig.as_ref()),
            self.public_key()
        ))
    }
}

struct Len(usize);

impl KeyType for Len {
    fn len(&self) -> usize {
        self.0
    }
}

fn expand(prk: &Prk, info: &[&[u8]], len: usize) -> Vec<u8> {
    let mut out = vec![0; len];
    prk.expand(info, Len(len))
        .and_then(|okm| okm.fill(&mut out))
        .expect("HKDF lengths within bounds");
    out
}

/// `plaintext` encrypted for a subscription with public key `ua_public`
/// (uncompressed P-256) and `auth_secret`, as RFC 8291 has it: one
/// aes128gcm record, from a key and salt of POP's choosing each time.
pub fn encrypt(plaintext: &[u8], ua_public: &[u8], auth_secret: &[u8]) -> Result<Vec<u8>, String> {
    let as_private = PrivateKey::generate(&ECDH_P256).map_err(|e| e.to_string())?;
    let mut salt = [0u8; 16];
    aws_lc_rs::rand::fill(&mut salt).map_err(|e| e.to_string())?;
    encrypt_with(plaintext, ua_public, auth_secret, &as_private, salt)
}

/// [`encrypt`], with the key and salt given: the RFC's example is checked
/// so.
pub fn encrypt_with(
    plaintext: &[u8],
    ua_public: &[u8],
    auth_secret: &[u8],
    as_private: &PrivateKey,
    salt: [u8; 16],
) -> Result<Vec<u8>, String> {
    if ua_public.len() != 65 || ua_public[0] != 4 {
        return Err("the subscription's key isn't an uncompressed P-256 key".into());
    }
    if auth_secret.len() != 16 {
        return Err("the subscription's auth secret isn't 16 bytes".into());
    }
    let as_public = as_private.compute_public_key().map_err(|e| e.to_string())?;
    let as_public = as_public.as_ref();
    let ecdh = agreement::agree(
        as_private,
        UnparsedPublicKey::new(&ECDH_P256, ua_public),
        aws_lc_rs::error::Unspecified,
        |secret| Ok(secret.to_vec()),
    )
    .map_err(|_| "the subscription's key isn't on the curve".to_owned())?;
    // RFC 8291 3.3, 3.4.
    let prk_key = Salt::new(HKDF_SHA256, auth_secret).extract(&ecdh);
    let ikm = expand(&prk_key, &[b"WebPush: info\0", ua_public, as_public], 32);
    let prk = Salt::new(HKDF_SHA256, &salt).extract(&ikm);
    let cek = expand(&prk, &[b"Content-Encoding: aes128gcm\0"], 16);
    let nonce = expand(&prk, &[b"Content-Encoding: nonce\0"], 12);
    // One record: the plaintext, its last-record delimiter, no padding.
    let mut record = plaintext.to_vec();
    record.push(2);
    let key = LessSafeKey::new(UnboundKey::new(&AES_128_GCM, &cek).map_err(|e| e.to_string())?);
    key.seal_in_place_append_tag(
        Nonce::try_assume_unique_for_key(&nonce).map_err(|e| e.to_string())?,
        Aad::empty(),
        &mut record,
    )
    .map_err(|e| e.to_string())?;
    // RFC 8188 2.1: salt, record size, key id length, key id (as_public).
    let mut out = Vec::with_capacity(86 + record.len());
    out.extend_from_slice(&salt);
    out.extend_from_slice(&4096u32.to_be_bytes());
    out.push(as_public.len() as u8);
    out.extend_from_slice(as_public);
    out.extend_from_slice(&record);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn b64(s: &str) -> Vec<u8> {
        URL_SAFE_NO_PAD.decode(s.replace([' ', '\n'], "")).unwrap()
    }

    #[test]
    fn the_rfcs_example_encrypts_as_the_rfc_says() {
        // RFC 8291, section 5 and appendix A, as published.
        let as_private = PrivateKey::from_private_key(
            &ECDH_P256,
            &b64("yfWPiYE-n46HLnH0KqZOF1fJJU3MYrct3AELtAQ-oRw"),
        )
        .unwrap();
        assert_eq!(
            as_private.compute_public_key().unwrap().as_ref(),
            b64(
                "BP4z9KsN6nGRTbVYI_c7VJSPQTBtkgcy27mlmlMoZIIgDll6e3vCYLocInmYWAmS6TlzAC8wEqKK6PBru3jl7A8"
            )
        );
        let salt: [u8; 16] = b64("DGv6ra1nlYgDCS1FRnbzlw").try_into().unwrap();
        let body = encrypt_with(
            b"When I grow up, I want to be a watermelon",
            &b64("BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcxaOzi6-AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4"),
            &b64("BTBZMqHH6r4Tts7J_aSIgg"),
            &as_private,
            salt,
        )
        .unwrap();
        assert_eq!(
            URL_SAFE_NO_PAD.encode(&body),
            "DGv6ra1nlYgDCS1FRnbzlwAAEABBBP4z9KsN6nGRTbVYI_c7VJSPQTBtkgcy27ml\
             mlMoZIIgDll6e3vCYLocInmYWAmS6TlzAC8wEqKK6PBru3jl7A_yl95bQpu6cVPT\
             pK4Mqgkf1CXztLVBSt2Ks3oZwbuwXPXLWyouBWLVWGNWQexSgSxsj_Qulcy4a-fN"
        );
    }

    #[test]
    fn a_key_that_isnt_one_is_refused() {
        let k = PrivateKey::generate(&ECDH_P256).unwrap();
        let auth = [0u8; 16];
        assert!(encrypt_with(b"x", &[4; 64], &auth, &k, [0; 16]).is_err());
        assert!(
            encrypt_with(b"x", &[4; 65], &auth, &k, [0; 16]).is_err(),
            "not on the curve"
        );
        let ua = PrivateKey::generate(&ECDH_P256)
            .unwrap()
            .compute_public_key()
            .unwrap();
        assert!(encrypt_with(b"x", ua.as_ref(), &[0; 8], &k, [0; 16]).is_err());
        assert!(encrypt_with(b"x", ua.as_ref(), &auth, &k, [0; 16]).is_ok());
    }

    #[test]
    fn vapid_signs_for_the_push_services_origin_and_its_signature_checks() {
        use aws_lc_rs::signature::{ECDSA_P256_SHA256_FIXED, UnparsedPublicKey as Verify};
        let (v, pkcs8) = Vapid::generate();
        assert_eq!(
            Vapid::from_pkcs8(&pkcs8).unwrap().public_key(),
            v.public_key()
        );
        let auth = v
            .authorization(
                "https://fcm.googleapis.com/fcm/send/abc",
                "mailto:pop@example.org",
                1_000,
            )
            .unwrap();
        let (t, k) = auth
            .strip_prefix("vapid t=")
            .and_then(|r| r.split_once(", k="))
            .unwrap();
        assert_eq!(k, v.public_key());
        let mut parts = t.split('.');
        let (h, c, s) = (
            parts.next().unwrap(),
            parts.next().unwrap(),
            parts.next().unwrap(),
        );
        let claims: serde_json::Value = serde_json::from_slice(&b64(c)).unwrap();
        assert_eq!(
            claims,
            serde_json::json!({ "aud": "https://fcm.googleapis.com", "exp": 1_000 + 43_200, "sub": "mailto:pop@example.org" })
        );
        Verify::new(&ECDSA_P256_SHA256_FIXED, b64(k))
            .verify(format!("{h}.{c}").as_bytes(), &b64(s))
            .expect("signed by POP's key");
        // And a tampered claim does not check.
        let forged = URL_SAFE_NO_PAD.encode(r#"{"aud":"https://elsewhere","exp":1,"sub":"x"}"#);
        assert!(
            Verify::new(&ECDSA_P256_SHA256_FIXED, b64(k))
                .verify(format!("{h}.{forged}").as_bytes(), &b64(s))
                .is_err()
        );
    }

    #[test]
    fn pop_posts_only_to_the_push_services() {
        for ok in [
            "https://fcm.googleapis.com/fcm/send/abc",
            "https://updates.push.services.mozilla.com/wpush/v2/abc",
            "https://web.push.apple.com/QOy-abc",
            "https://wns2-par02p.notify.windows.com/w/?token=abc",
        ] {
            assert!(allowed(ok, PUSH_SERVICES), "{ok}");
        }
        for bad in [
            "http://fcm.googleapis.com/fcm/send/abc",
            "https://fcm.googleapis.com:8443/fcm/send/abc",
            "https://fcm.googleapis.com@192.168.1.1/x",
            "https://fcm.googleapis.com.evil.example/x",
            "https://evilnotify.windows.com/x",
            "https://wns2-par02p.notify.windows.com:8443/x",
            "https://notify.windows.com/x",
            "https://192.168.1.1/x",
            "https://localhost/x",
            "not a url",
        ] {
            assert!(!allowed(bad, PUSH_SERVICES), "{bad}");
        }
    }
}

// ---- subscriptions, and pushing to them -------------------------------------

/// What a phone is sent: the message, and where tapping it opens.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Alert {
    pub title: String,
    pub body: Option<String>,
    /// POP's page to open.
    pub url: String,
    /// So a second alert of the same event replaces the first.
    pub tag: String,
}

/// POP's pushing: its key, and where it may post.
#[derive(Clone)]
pub struct Pusher {
    db: sqlx::SqlitePool,
    vapid: std::sync::Arc<Vapid>,
    http: reqwest::Client,
    allowed: Vec<String>,
    /// How the push services reach whoever runs POP: its public address.
    contact: String,
}

impl Pusher {
    /// POP's pushing, its key made now if it has none. `allowed` is
    /// [`PUSH_SERVICES`] but in tests.
    pub async fn load(
        db: sqlx::SqlitePool,
        contact: &str,
        allowed: &[&str],
    ) -> Result<Self, String> {
        let kept: Option<Vec<u8>> = sqlx::query_scalar("SELECT pkcs8 FROM push_key WHERE id = 1")
            .fetch_optional(&db)
            .await
            .map_err(|e| e.to_string())?;
        let vapid = match kept {
            Some(k) => Vapid::from_pkcs8(&k)?,
            None => {
                let (v, pkcs8) = Vapid::generate();
                // Two starting at once keep the first; read back what won.
                sqlx::query(
                    "INSERT INTO push_key (id, pkcs8) VALUES (1, ?) ON CONFLICT (id) DO NOTHING",
                )
                .bind(&pkcs8)
                .execute(&db)
                .await
                .map_err(|e| e.to_string())?;
                let k: Vec<u8> = sqlx::query_scalar("SELECT pkcs8 FROM push_key WHERE id = 1")
                    .fetch_one(&db)
                    .await
                    .map_err(|e| e.to_string())?;
                if k == pkcs8 {
                    v
                } else {
                    Vapid::from_pkcs8(&k)?
                }
            }
        };
        let http = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(15))
            // A push service answers; it never sends POP elsewhere.
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|e| e.to_string())?;
        Ok(Self {
            db,
            vapid: std::sync::Arc::new(vapid),
            http,
            allowed: allowed.iter().map(|s| (*s).to_owned()).collect(),
            contact: contact.to_owned(),
        })
    }

    pub fn public_key(&self) -> String {
        self.vapid.public_key()
    }

    pub fn allows(&self, endpoint: &str) -> bool {
        let a: Vec<&str> = self.allowed.iter().map(String::as_str).collect();
        allowed(endpoint, &a)
    }

    /// Push `alert` to each phone `user_id` allowed alerts on: how many
    /// took it. One the push service says is gone is forgotten.
    pub async fn push(&self, user_id: i64, alert: &Alert, high: bool) -> usize {
        let subs: Vec<(i64, String, Vec<u8>, Vec<u8>)> = match sqlx::query_as(
            "SELECT id, endpoint, p256dh, auth FROM push_subscriptions WHERE user_id = ? ORDER BY id",
        )
        .bind(user_id)
        .fetch_all(&self.db)
        .await
        {
            Ok(s) => s,
            Err(e) => {
                tracing::error!("member {user_id}'s phones for alerts: {e}");
                return 0;
            }
        };
        let payload = serde_json::to_vec(alert).expect("an alert serializes");
        let mut took = 0;
        for (id, endpoint, p256dh, auth) in subs {
            match self.post(&endpoint, &p256dh, &auth, &payload, high).await {
                Ok(()) => took += 1,
                Err(Pushed::Gone) => {
                    tracing::info!(
                        "member {user_id}'s phone {id} no longer takes alerts: forgotten"
                    );
                    let _ = sqlx::query("DELETE FROM push_subscriptions WHERE id = ?")
                        .bind(id)
                        .execute(&self.db)
                        .await;
                }
                Err(Pushed::Failed(e)) => {
                    tracing::warn!("an alert to member {user_id}'s phone {id}: {e}");
                }
            }
        }
        took
    }

    async fn post(
        &self,
        endpoint: &str,
        p256dh: &[u8],
        auth: &[u8],
        payload: &[u8],
        high: bool,
    ) -> Result<(), Pushed> {
        // Checked as it was kept, and again now: the list may have changed.
        if !self.allows(endpoint) {
            return Err(Pushed::Gone);
        }
        let body = encrypt(payload, p256dh, auth).map_err(Pushed::Failed)?;
        let authorization = self
            .vapid
            .authorization(endpoint, &self.contact, crate::users::now())
            .map_err(Pushed::Failed)?;
        let res = self
            .http
            .post(endpoint)
            .header("TTL", "86400")
            .header("Urgency", if high { "high" } else { "normal" })
            .header("Content-Encoding", "aes128gcm")
            .header("Content-Type", "application/octet-stream")
            .header("Authorization", authorization)
            .body(body)
            .send()
            .await
            .map_err(|e| Pushed::Failed(e.to_string()))?;
        match res.status().as_u16() {
            200..=299 => Ok(()),
            404 | 410 => Err(Pushed::Gone),
            s => Err(Pushed::Failed(format!("the push service answered {s}"))),
        }
    }
}

enum Pushed {
    Gone,
    Failed(String),
}

// ---- a member's phones (#70) -------------------------------------------------

use axum::{
    Extension, Json,
    extract::State,
    http::StatusCode,
    response::{IntoResponse, Response},
};

use crate::{
    AppState,
    api::{PushKey, PushSubscription, PushUnsubscribe, User},
};

fn refuse(code: StatusCode, why: impl Into<String>) -> Response {
    (code, Json(serde_json::json!({ "error": why.into() }))).into_response()
}

/// `GET /api/push/key`: POP's key, for a phone to subscribe with; 404 where
/// POP sends no alerts.
pub async fn key(State(state): State<AppState>) -> Response {
    match &state.push {
        Some(p) => Json(PushKey {
            key: p.public_key(),
        })
        .into_response(),
        None => refuse(StatusCode::NOT_FOUND, "POP sends no alerts here."),
    }
}

/// `POST /api/me/push`: this phone takes alerts, for the member signed in.
pub async fn subscribe(
    State(state): State<AppState>,
    Extension(me): Extension<User>,
    body: Result<Json<PushSubscription>, axum::extract::rejection::JsonRejection>,
) -> Response {
    let Some(pusher) = &state.push else {
        return refuse(StatusCode::NOT_FOUND, "POP sends no alerts here.");
    };
    let Json(sub) = match body {
        Ok(b) => b,
        Err(e) => return refuse(StatusCode::BAD_REQUEST, e.body_text()),
    };
    if sub.endpoint.len() > 2048 || !pusher.allows(&sub.endpoint) {
        return refuse(
            StatusCode::BAD_REQUEST,
            "POP sends alerts only through the push services browsers use.",
        );
    }
    let (Ok(p256dh), Ok(auth)) = (
        URL_SAFE_NO_PAD.decode(sub.keys.p256dh.trim_end_matches('=')),
        URL_SAFE_NO_PAD.decode(sub.keys.auth.trim_end_matches('=')),
    ) else {
        return refuse(
            StatusCode::BAD_REQUEST,
            "The subscription's keys aren't base64url.",
        );
    };
    // Tried now, so a subscription POP could never encrypt for is refused,
    // not kept.
    if let Err(e) = encrypt(b"", &p256dh, &auth) {
        return refuse(StatusCode::BAD_REQUEST, e);
    }
    // The same phone again, or a phone handed to another member: theirs now.
    match sqlx::query(
        "INSERT INTO push_subscriptions (user_id, endpoint, p256dh, auth, created_at) VALUES (?, ?, ?, ?, ?) \
         ON CONFLICT (endpoint) DO UPDATE SET user_id = excluded.user_id, p256dh = excluded.p256dh, \
           auth = excluded.auth, created_at = excluded.created_at",
    )
    .bind(me.id)
    .bind(&sub.endpoint)
    .bind(&p256dh)
    .bind(&auth)
    .bind(crate::users::now())
    .execute(&state.db)
    .await
    {
        Ok(_) => StatusCode::CREATED.into_response(),
        Err(e) => refuse(StatusCode::SERVICE_UNAVAILABLE, e.to_string()),
    }
}

/// `DELETE /api/me/push`: this phone takes no more alerts.
pub async fn unsubscribe(
    State(state): State<AppState>,
    Extension(me): Extension<User>,
    body: Result<Json<PushUnsubscribe>, axum::extract::rejection::JsonRejection>,
) -> Response {
    let Json(body) = match body {
        Ok(b) => b,
        Err(e) => return refuse(StatusCode::BAD_REQUEST, e.body_text()),
    };
    match sqlx::query("DELETE FROM push_subscriptions WHERE endpoint = ? AND user_id = ?")
        .bind(&body.endpoint)
        .bind(me.id)
        .execute(&state.db)
        .await
    {
        Ok(_) => StatusCode::NO_CONTENT.into_response(),
        Err(e) => refuse(StatusCode::SERVICE_UNAVAILABLE, e.to_string()),
    }
}
