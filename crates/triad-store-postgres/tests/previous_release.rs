//! Explicit setup for scripts/check-previous-release.sh.
use triad_store_postgres::PostgresStore;

#[tokio::test]
#[ignore = "prepares the database for the previous release compatibility job"]
async fn migrate_for_previous_release() {
    let url = std::env::var("TRIAD_TEST_DATABASE_URL")
        .expect("compatibility setup requires TRIAD_TEST_DATABASE_URL");
    let store = PostgresStore::connect(&url).await.expect("connect");
    store.migrate().await.expect("apply current migrations");
}
