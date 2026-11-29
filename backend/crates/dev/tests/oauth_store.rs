//! The OAuth store (`oauth_store.rs`) against `oauth-as`'s conformance
//! harness and real PostgreSQL. A test binary of its own, with nothing else
//! in it: the harness wants an empty store for every check and empties the
//! tables to get one. The store's own properties are in `dev/oauth_store.rs`.
use oauth_as::storage_conformance::StorageConformance;
use tokuly_dev::oauth_store::OAuthStore;
use tokuly_testkit::TestApp;

const MIGRATIONS: &[&str] = &["0001", "0100", "0400", "2400"];

async fn app() -> TestApp {
    TestApp::start(MIGRATIONS, |_, _, router| router).await
}

async fn empty(app: &TestApp) {
    sqlx::query(
        "TRUNCATE dev_oauth_clients, dev_oauth_consents, dev_oauth_device_grants, dev_oauth_codes, dev_oauth_access_tokens,
                  dev_oauth_refresh_tokens, dev_oauth_revocation_barriers",
    )
    .execute(&app.core.db)
    .await
    .expect("the store tables empty");
}

// One thread: the racers meet at the harness's rendezvous by polling one another, whatever the
// machine's load (on several threads a busy machine makes them miss it, and the harness reports
// `harness/race_setup`); their statements still race in PostgreSQL, each on its own connection.
// A take written as read-then-delete is caught this way (all three `atomic_take` checks).
#[tokio::test(flavor = "current_thread")]
async fn the_store_meets_the_storage_contract() {
    let app = app().await;
    let (db, keys) = (app.core.db.clone(), app.core.keys.clone());
    let violations = StorageConformance::new(|| {
        let (app, db, keys) = (&app, db.clone(), keys.clone());
        async move {
            empty(app).await;
            OAuthStore::new(db, keys)
        }
    })
    // Spawned tasks: the atomicity checks race.
    .with_spawn(|task| {
        tokio::spawn(task);
    })
    .run()
    .await;
    assert!(violations.is_empty(), "{violations:#?}");
}
