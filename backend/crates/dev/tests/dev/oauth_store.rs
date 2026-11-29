//! The OAuth store's own properties: what the conformance harness
//! (`tests/oauth_store.rs`) does not look at.
use std::time::{Duration, SystemTime};

use oauth_as::{
    ClientId, DeviceGrant, DeviceGrantState,
    scope::ScopeSet,
    store::{RevocationWindow, Storage, WriteOutcome},
    token::{IssuedToken, RefreshTokenRecord},
};
use tokuly_core::keys::Keys;
use tokuly_dev::oauth_store::OAuthStore;

use crate::common::*;

fn device_grant(device_code: &str, user_code: &str) -> DeviceGrant {
    let now = SystemTime::now();
    DeviceGrant {
        device_code: device_code.to_owned(),
        user_code: user_code.to_owned(),
        client_id: ClientId::new("app-rotation"),
        scope: ScopeSet::parse("profile:read").expect("a scope"),
        state: DeviceGrantState::Pending,
        created_at: now,
        expires_at: now + Duration::from_secs(600),
        interval: Duration::from_secs(5),
        last_poll_at: None,
    }
}

#[tokio::test]
async fn records_survive_a_change_of_the_server_secret() {
    let Ctx { app, .. } = start().await;
    let old = OAuthStore::new(app.core.db.clone(), Keys::new("old-secret-old-secret-old-secret!"));
    let grant = device_grant("dc-rotation", "WDJB-MJHT");
    old.put_device_grant(grant.clone()).await.unwrap();

    // TOKULY_SECRET changed; the old one is kept as TOKULY_SECRET_PREVIOUS.
    let new = OAuthStore::new(
        app.core.db.clone(),
        Keys::new("new-secret-new-secret-new-secret!").with_previous("old-secret-old-secret-old-secret!"),
    );
    assert_eq!(new.find_device_grant_by_user_code("WDJBMJHT").await.unwrap(), Some(grant.clone()));
    let approved = DeviceGrant { state: DeviceGrantState::Approved { subject: "u1".into() }, ..grant.clone() };
    assert!(new.compare_and_swap_device_grant(&DeviceGrantState::Pending, approved.clone()).await.unwrap());
    assert_eq!(new.take_device_grant("dc-rotation").await.unwrap(), Some(approved));
    assert_eq!(new.take_device_grant("dc-rotation").await.unwrap(), None, "single use across the change");

    // Without the previous secret, a row nobody touched is out of reach
    // until `tokuly rekey` has run (the test below).
    old.put_device_grant(device_grant("dc-orphan", "BCDF-GHJK")).await.unwrap();
    let only_new = OAuthStore::new(app.core.db.clone(), Keys::new("new-secret-new-secret-new-secret!"));
    assert_eq!(only_new.get_device_grant("dc-orphan").await.unwrap(), None);
}

#[tokio::test]
async fn nothing_readable_is_stored() {
    let Ctx { app, .. } = start().await;
    let store = OAuthStore::new(app.core.db.clone(), app.core.keys.clone());
    store.put_device_grant(device_grant("dc-secret-value", "LMNP-QRST")).await.unwrap();
    let row: (String, String, Vec<u8>) = sqlx::query_as(
        "SELECT code_hash, user_code_hash, sealed FROM dev_oauth_device_grants WHERE client_id = 'app-rotation' AND code_hash = $1",
    )
    .bind(app.core.keys.token_hash("dc-secret-value"))
    .fetch_one(&app.core.db)
    .await
    .unwrap();
    let stored = format!("{} {} {}", row.0, row.1, String::from_utf8_lossy(&row.2));
    for secret in ["dc-secret-value", "LMNPQRST", "LMNP-QRST"] {
        assert!(!stored.contains(secret), "{secret} is stored readable");
    }
    store.take_device_grant("dc-secret-value").await.unwrap();
}

/// An access token of a refresh family, as the server would issue one. The
/// record is `#[non_exhaustive]`, so it is built the way the store reads it.
fn family_token(access_token: &str, family_id: &str) -> IssuedToken {
    let at = |t: SystemTime| {
        let since = t.duration_since(SystemTime::UNIX_EPOCH).unwrap();
        serde_json::json!({ "secs_since_epoch": since.as_secs(), "nanos_since_epoch": since.subsec_nanos() })
    };
    let now = SystemTime::now();
    serde_json::from_value(serde_json::json!({
        "access_token": access_token,
        "client_id": "app-race",
        "subject": "u1",
        "scope": "profile:read",
        "resource": [],
        "issued_at": at(now),
        "grant_established_at": at(now - Duration::from_secs(60)),
        "expires_at": at(now + Duration::from_secs(3600)),
        "family_id": family_id,
    }))
    .expect("an IssuedToken")
}

/// A refresh token of a chain without an absolute lifetime: what nobody may
/// lose to a change of the server secret.
fn lasting_refresh_token(refresh_token: &str, family_id: &str) -> RefreshTokenRecord {
    let since = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap();
    serde_json::from_value(serde_json::json!({
        "refresh_token": refresh_token,
        "client_id": "app-rekey",
        "subject": "u1",
        "scope": "profile:read",
        "resource": [],
        "grant_established_at": { "secs_since_epoch": since.as_secs(), "nanos_since_epoch": since.subsec_nanos() },
        "expires_at": null,
        "family_id": family_id,
        "state": "Active",
    }))
    .expect("a RefreshTokenRecord")
}

#[tokio::test]
async fn tokuly_rekey_moves_every_record_to_the_new_secret() {
    let Ctx { app, .. } = start().await;
    let (old_secret, new_secret) = ("rekey-old-rekey-old-rekey-old-rekey", "rekey-new-rekey-new-rekey-new-rekey");
    let old = OAuthStore::new(app.core.db.clone(), Keys::new(old_secret));
    let grant = device_grant("dc-rekey", "XRKY-VWXZ");
    old.put_device_grant(grant.clone()).await.unwrap();
    let access = family_token("at-rekey", "family-rekey");
    assert!(old.put_token(access.clone()).await.unwrap().is_applied());
    let refresh = lasting_refresh_token("rt-rekey", "family-rekey");
    assert!(old.put_refresh_token(refresh.clone()).await.unwrap().is_applied());

    // TOKULY_SECRET changed, the old one is the previous one, `tokuly rekey` ran ...
    let rotated = Keys::new(new_secret).with_previous(old_secret);
    for column in tokuly_dev::SEALED {
        tokuly_core::rekey::rekey(&app.core.db, &rotated, column).await.unwrap();
    }
    // ... and the previous one is gone: everything is found under the new one alone.
    let new = OAuthStore::new(app.core.db.clone(), Keys::new(new_secret));
    assert_eq!(new.find_device_grant_by_user_code("XRKYVWXZ").await.unwrap(), Some(grant.clone()));
    assert_eq!(new.get_token("at-rekey").await.unwrap().as_deref(), Some(&access));
    assert_eq!(new.get_refresh_token("rt-rekey").await.unwrap().as_deref(), Some(&refresh));
    assert_eq!(new.take_device_grant("dc-rekey").await.unwrap(), Some(grant));
    assert_eq!(new.take_device_grant("dc-rekey").await.unwrap(), None, "still single use");
    assert_eq!(new.take_refresh_token("rt-rekey").await.unwrap(), Some(refresh));
    assert_eq!(new.take_refresh_token("rt-rekey").await.unwrap(), None);
    new.delete_token("at-rekey").await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_token_written_while_its_family_is_revoked_does_not_survive() {
    let Ctx { app, .. } = start().await;
    let store = OAuthStore::new(app.core.db.clone(), app.core.keys.clone());
    for round in 0..20 {
        let family = format!("family-race-{round}-{}", uuid::Uuid::now_v7());
        let token = family_token(&format!("at-race-{family}"), &family);
        let window =
            RevocationWindow { recorded_at: SystemTime::now(), until: SystemTime::now() + Duration::from_secs(3600) };
        let (writer, revoker) = (store.clone(), store.clone());
        let (put, family_id) = (token.clone(), family.clone());
        let (written, revoked) = tokio::join!(
            tokio::spawn(async move { writer.put_token(put).await }),
            tokio::spawn(async move { revoker.revoke_token_family(&family_id, window).await })
        );
        let (written, revoked) = (written.unwrap().unwrap(), revoked.unwrap().unwrap());
        // Whichever came first, the revocation stands: refused, or written and then removed.
        assert_eq!(store.get_token(&token.access_token).await.unwrap(), None, "round {round}: {written:?}, {revoked}");
        assert_eq!(store.put_token(token).await.unwrap(), WriteOutcome::RefusedRevoked, "the family stays closed");
    }
}

/// Migration 2404 turns every row of `dev_authorizations` into a consent
/// record it builds in SQL; this is its expression over one such row, and
/// the library must read what it builds.
#[tokio::test]
async fn an_authorization_moved_by_the_migration_is_a_consent_the_library_reads() {
    let Ctx { app, .. } = start().await;
    let (id, app_id, user_id) = (uuid::Uuid::now_v7(), uuid::Uuid::now_v7(), uuid::Uuid::now_v7());
    let created_at = chrono::DateTime::parse_from_rfc3339("2026-11-02T03:04:05.123456Z").unwrap().to_utc();
    let (record, granted_at_ns): (serde_json::Value, i64) = sqlx::query_as(
        "SELECT jsonb_build_object(
                    'consent_id', replace(a.id::text, '-', ''),
                    'client_id', a.app_id::text,
                    'subject', a.user_id::text,
                    'scope', array_to_string(a.scopes, ' '),
                    'resource', '[]'::jsonb,
                    'granted_at', jsonb_build_object(
                        'secs_since_epoch', floor(extract(epoch FROM a.created_at))::bigint,
                        'nanos_since_epoch', extract(microseconds FROM a.created_at)::bigint % 1000000 * 1000),
                    'authentication', NULL),
                (floor(extract(epoch FROM a.created_at)) * 1000000000 + extract(microseconds FROM a.created_at)::bigint % 1000000 * 1000)::bigint
         FROM (VALUES ($1::uuid, $2::uuid, $3::uuid, $4::text[], $5::timestamptz)) AS a(id, app_id, user_id, scopes, created_at)",
    )
    .bind(id)
    .bind(app_id)
    .bind(user_id)
    .bind(vec!["chat:read".to_owned(), "identity:read".to_owned()])
    .bind(created_at)
    .fetch_one(&app.core.db)
    .await
    .unwrap();
    let consent: oauth_as::consent::ConsentRecord = serde_json::from_value(record).expect("a consent record");
    assert_eq!(consent.consent_id.as_ref(), id.simple().to_string());
    assert_eq!(
        (consent.client_id.as_str(), consent.subject.as_ref()),
        (app_id.to_string().as_str(), user_id.to_string().as_str())
    );
    assert!(consent.scope.contains("chat:read") && consent.scope.contains("identity:read") && consent.scope.len() == 2);
    let granted: SystemTime = created_at.into();
    assert_eq!(consent.granted_at, granted, "to the microsecond");
    assert_eq!(granted_at_ns, granted.duration_since(SystemTime::UNIX_EPOCH).unwrap().as_nanos() as i64);
    assert!(consent.resource.is_empty() && consent.authentication.is_none());
}
