//! Location history imports: what an import adds, who sees it, sharing,
//! undoing, cancelling, suggestions and limits.
mod common;

use common::*;
use tokuly_core::storage::Bucket;
use tokuly_media::{assets, testing};
use tokuly_proto::{
    common::BoundingBox,
    geo::*,
    media::{AssetKind, AssetPurpose},
};
use tokuly_testkit::{RpcError, TestUser};
use uuid::Uuid;

/// The anonymised exports of the parser tests.
fn fixture(name: &str) -> Vec<u8> {
    let path = format!("{}/tests/fixtures/import/{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read(&path).unwrap_or_else(|e| panic!("{path}: {e}"))
}

/// A ready upload of `bytes` for importing, as media leaves one.
async fn upload(ctx: &Ctx, user: &TestUser, bytes: Vec<u8>, sha256: &str) -> Uuid {
    let core = &ctx.app.core;
    let row =
        testing::ready_asset(core, user.id, AssetPurpose::ASSET_PURPOSE_LOCATION_IMPORT, AssetKind::ASSET_KIND_FILE)
            .await
            .unwrap();
    sqlx::query("UPDATE media_assets SET sha256 = $2, size_bytes = $3, file_name = 'export.json' WHERE id = $1")
        .bind(row.id)
        .bind(sha256)
        .bind(bytes.len() as i64)
        .execute(&core.db)
        .await
        .unwrap();
    core.storage.put(Bucket::Private, &row.original_key, bytes, "application/octet-stream").await.unwrap();
    row.id
}

async fn start(ctx: &Ctx, user: &TestUser, asset_id: Uuid, shared: bool) -> Result<Import, RpcError> {
    let request = StartImportRequest { asset_id: asset_id.to_string(), shared, ..Default::default() };
    let response: StartImportResponse = ctx.rpc("ImportService", "StartImport", user, &request).await?;
    Ok(response.import.into_option().unwrap())
}

async fn get(ctx: &Ctx, user: &TestUser, import_id: &str) -> Result<Import, RpcError> {
    let request = GetImportRequest { import_id: import_id.into(), ..Default::default() };
    let response: GetImportResponse = ctx.rpc("ImportService", "GetImport", user, &request).await?;
    Ok(response.import.into_option().unwrap())
}

async fn call(ctx: &Ctx, user: &TestUser, method: &str, import_id: &str) -> Result<Import, RpcError> {
    let request = serde_json::json!({ "importId": import_id });
    let response: serde_json::Value = ctx.rpc("ImportService", method, user, &request).await?;
    Ok(get(ctx, user, response["import"]["id"].as_str().unwrap_or(import_id)).await.unwrap())
}

async fn set_shared(ctx: &Ctx, user: &TestUser, import_id: &str, shared: bool) -> Import {
    let request = SetImportSharedRequest { import_id: import_id.into(), shared, ..Default::default() };
    let response: SetImportSharedResponse = ctx.rpc("ImportService", "SetImportShared", user, &request).await.unwrap();
    response.import.into_option().unwrap()
}

/// Imports a fixture to the end (the job run in place of a worker).
async fn import(ctx: &Ctx, user: &TestUser, name: &str, shared: bool) -> Import {
    let asset_id = upload(ctx, user, fixture(name), &format!("sha-{name}-{}", Uuid::new_v4())).await;
    let started = start(ctx, user, asset_id, shared).await.unwrap();
    ctx.geo.run_import(started.id.parse().unwrap()).await.unwrap();
    get(ctx, user, &started.id).await.unwrap()
}

/// A box around central Tokyo, where every fixture is.
fn tokyo() -> BoundingBox {
    BoundingBox {
        south_west: lat_lng((35.60, 139.65)).into(),
        north_east: lat_lng((35.78, 139.85)).into(),
        ..Default::default()
    }
}

async fn cells(ctx: &Ctx, viewer: &TestUser, owner: &TestUser) -> Vec<String> {
    let request =
        GetCellsRequest { user_id: owner.id.to_string(), bounds: tokyo().into(), zoom: 16.0, ..Default::default() };
    let response: GetCellsResponse = ctx.footprints("GetCells", viewer, &request).await.unwrap();
    response.cells
}

async fn total(ctx: &Ctx, viewer: &TestUser, owner: &TestUser) -> i64 {
    let request = GetFootprintStatsRequest { user_id: owner.id.to_string(), ..Default::default() };
    let response: GetFootprintStatsResponse = ctx.footprints("GetStats", viewer, &request).await.unwrap();
    response.total_cell_count
}

async fn suggestions(ctx: &Ctx, user: &TestUser) -> Vec<PlaceSuggestion> {
    let response: ListPlaceSuggestionsResponse =
        ctx.places("ListPlaceSuggestions", user, &ListPlaceSuggestionsRequest::default()).await.unwrap();
    response
        .suggestions
        .into_iter()
        .filter(|s| s.source.as_known() == Some(PlaceSuggestionSource::PLACE_SUGGESTION_SOURCE_IMPORT))
        .collect()
}

async fn dismiss(ctx: &Ctx, user: &TestUser, id: &str) -> Result<DismissPlaceSuggestionResponse, RpcError> {
    let request = DismissPlaceSuggestionRequest { suggestion_id: id.into(), ..Default::default() };
    ctx.places("DismissPlaceSuggestion", user, &request).await
}

async fn asset_exists(ctx: &Ctx, asset_id: Uuid) -> bool {
    assets::find(&ctx.app.core, asset_id).await.unwrap().is_some()
}

#[tokio::test]
async fn an_import_is_its_owners_alone_until_shared() {
    let ctx = start_with_defaults().await;
    let (aoi, ren) = (ctx.app.user("aoi").await, ctx.app.user("ren").await);
    ctx.befriend(&aoi, &ren).await;

    let done = import(&ctx, &aoi, "Records.json", false).await;
    assert_eq!(done.status.as_known(), Some(ImportStatus::IMPORT_STATUS_COMPLETED));
    assert_eq!(
        done.formats.iter().filter_map(|f| f.as_known()).collect::<Vec<_>>(),
        [ImportFormat::IMPORT_FORMAT_TAKEOUT_RECORDS]
    );
    assert!(done.new_cell_count > 0);
    assert!(done.oldest_at.is_set() && done.newest_at.is_set());

    // The owner sees the cells and counts them; a friend who sees the scratch map gets nothing of them.
    let mine = cells(&ctx, &aoi, &aoi).await;
    assert_eq!(mine.len() as i64, done.new_cell_count);
    assert!(cells(&ctx, &ren, &aoi).await.is_empty());
    assert_eq!(total(&ctx, &aoi, &aoi).await, done.new_cell_count);
    assert_eq!(total(&ctx, &ren, &aoi).await, 0);

    // Nothing announced: no feed entry (no XP), no new-region news; one private notification.
    assert!(ctx.activities_of(aoi.id, "geo.new_region").await.is_empty());
    assert!(ctx.notifications_for(aoi.id, "geo.new_region").await.is_empty());
    assert_eq!(ctx.notifications_for(aoi.id, "geo.import_completed").await.len(), 1);
    assert!(ctx.notifications_for(ren.id, "geo.import_completed").await.is_empty());

    // Shared, the friend sees them; unshared again, not any more.
    assert!(set_shared(&ctx, &aoi, &done.id, true).await.shared);
    assert_eq!(cells(&ctx, &ren, &aoi).await, mine);
    assert_eq!(total(&ctx, &ren, &aoi).await, done.new_cell_count);
    assert_eq!(total(&ctx, &aoi, &aoi).await, done.new_cell_count, "no double count for the owner");
    assert!(ctx.activities_of(aoi.id, "geo.new_region").await.is_empty(), "sharing announces nothing either");
    set_shared(&ctx, &aoi, &done.id, false).await;
    assert!(cells(&ctx, &ren, &aoi).await.is_empty());
    assert_eq!(cells(&ctx, &aoi, &aoi).await, mine);
}

#[tokio::test]
async fn the_file_is_deleted_once_read_and_someone_elses_import_is_not_found() {
    let ctx = start_with_defaults().await;
    let (aoi, ren) = (ctx.app.user("aoi").await, ctx.app.user("ren").await);
    let asset_id = upload(&ctx, &aoi, fixture("Timeline.json"), "sha-timeline").await;
    let started = start(&ctx, &aoi, asset_id, false).await.unwrap();
    assert_eq!(started.status.as_known(), Some(ImportStatus::IMPORT_STATUS_QUEUED));
    let error = get(&ctx, &ren, &started.id).await.unwrap_err();
    assert_eq!(error.reason, "IMPORT_NOT_FOUND");
    assert_eq!(call(&ctx, &ren, "UndoImport", &started.id).await.unwrap_err().reason, "IMPORT_NOT_FOUND");

    // While it is queued, a second one waits.
    let second = upload(&ctx, &aoi, fixture("walk-1.1.gpx"), "sha-walk").await;
    assert_eq!(start(&ctx, &aoi, second, false).await.unwrap_err().reason, "IMPORT_RUNNING");

    ctx.geo.run_import(started.id.parse().unwrap()).await.unwrap();
    assert!(!asset_exists(&ctx, asset_id).await, "the export is not kept");
    // The same file again is the same import.
    let again = upload(&ctx, &aoi, fixture("Timeline.json"), "sha-timeline").await;
    assert_eq!(start(&ctx, &aoi, again, false).await.unwrap().id, started.id);
    assert!(!asset_exists(&ctx, again).await);
}

#[tokio::test]
async fn importing_the_same_history_twice_adds_nothing() {
    let ctx = start_with_defaults().await;
    let aoi = ctx.app.user("aoi").await;
    let first = import(&ctx, &aoi, "2021_MARCH.json", false).await;
    let before = (cells(&ctx, &aoi, &aoi).await, total(&ctx, &aoi, &aoi).await, suggestions(&ctx, &aoi).await.len());
    // A different file (a new checksum) with the same history.
    let second = import(&ctx, &aoi, "2021_MARCH.json", false).await;
    assert_ne!(first.id, second.id);
    assert_eq!(second.new_cell_count, 0);
    assert_eq!(second.new_country_count, 0);
    let after = (cells(&ctx, &aoi, &aoi).await, total(&ctx, &aoi, &aoi).await, suggestions(&ctx, &aoi).await.len());
    assert_eq!(before, after);
    // Shared twice over: still counted once.
    set_shared(&ctx, &aoi, &first.id, true).await;
    set_shared(&ctx, &aoi, &second.id, true).await;
    assert_eq!(total(&ctx, &aoi, &aoi).await, before.1);
}

#[tokio::test]
async fn undoing_removes_what_the_import_added_but_not_what_was_reached_live() {
    let ctx = start_with_defaults().await;
    let (aoi, ren) = (ctx.app.user("aoi").await, ctx.app.user("ren").await);
    ctx.befriend(&aoi, &ren).await;
    let done = import(&ctx, &aoi, "Records.json", true).await;
    assert!(!cells(&ctx, &ren, &aoi).await.is_empty());

    // Aoi is at Tokyo Station live, a cell the import brought in (the
    // first fix of an account only places the pin).
    ctx.at(&aoi, (35.681236, 139.767125)).await;
    ctx.at(&aoi, (35.681236, 139.767125)).await;
    let station = tokuly_geo::math::cell_hex(tokuly_geo::math::cell_to_db(
        tokuly_geo::math::cell_at(35.681236, 139.767125, tokuly_geo::math::CELL_RESOLUTION).unwrap(),
    ));

    let undone = call(&ctx, &aoi, "UndoImport", &done.id).await.unwrap();
    assert_eq!(undone.status.as_known(), Some(ImportStatus::IMPORT_STATUS_UNDONE));
    assert_eq!(cells(&ctx, &aoi, &aoi).await, std::slice::from_ref(&station), "the live footprint stays");
    assert_eq!(cells(&ctx, &ren, &aoi).await, [station]);
    // Undoing again changes nothing.
    assert_eq!(call(&ctx, &aoi, "UndoImport", &done.id).await.unwrap().status, undone.status);
}

#[tokio::test]
async fn suggestions_are_confirmed_or_dismissed_by_their_owner_only() {
    let ctx = start_with_defaults().await;
    let (aoi, ren) = (ctx.app.user("aoi").await, ctx.app.user("ren").await);
    import(&ctx, &aoi, "2021_MARCH.json", false).await;
    let offered = suggestions(&ctx, &aoi).await;
    let station = offered.iter().find(|s| s.suggested_name == "東京駅").expect("the named visit is suggested").clone();
    assert_eq!(station.address, "東京都千代田区丸の内1丁目");
    assert!(offered.iter().any(|s| s.suggested_label.as_known() == Some(PlaceLabel::PLACE_LABEL_HOME)));
    assert!(suggestions(&ctx, &ren).await.is_empty());

    // Someone else's suggestion is one that does not exist, for dismissing and for confirming.
    assert_eq!(dismiss(&ctx, &ren, &station.id).await.unwrap_err().reason, "SUGGESTION_NOT_FOUND");
    assert_eq!(dismiss(&ctx, &ren, &Uuid::new_v4().to_string()).await.unwrap_err().reason, "SUGGESTION_NOT_FOUND");
    let place = |_: &TestUser| CreatePlaceRequest {
        name: "駅".into(),
        center: lat_lng((35.6812, 139.7671)).into(),
        suggestion_id: station.id.clone(),
        ..Default::default()
    };
    let refused = ctx.places::<_, CreatePlaceResponse>("CreatePlace", &ren, &place(&ren)).await.unwrap_err();
    assert_eq!(refused.reason, "SUGGESTION_NOT_FOUND");
    let theirs: ListMyPlacesResponse = ctx.places("ListMyPlaces", &ren, &ListMyPlacesRequest::default()).await.unwrap();
    assert!(theirs.places.is_empty(), "the refused place was not made");

    // The owner confirms it: a place, and the suggestion is gone.
    let made: CreatePlaceResponse = ctx.places("CreatePlace", &aoi, &place(&aoi)).await.unwrap();
    assert!(made.place.is_set());
    assert!(suggestions(&ctx, &aoi).await.iter().all(|s| s.id != station.id));
    assert_eq!(dismiss(&ctx, &aoi, &station.id).await.unwrap_err().reason, "SUGGESTION_NOT_FOUND");

    // A dismissed one is not offered again, not even by importing the same history.
    let other = suggestions(&ctx, &aoi).await.remove(0);
    dismiss(&ctx, &aoi, &other.id).await.unwrap();
    import(&ctx, &aoi, "2021_MARCH.json", false).await;
    assert!(suggestions(&ctx, &aoi).await.iter().all(|s| s.id != other.id && s.id != station.id));
}

#[tokio::test]
async fn cancelled_and_unreadable_imports_leave_nothing() {
    let ctx = start_with_defaults().await;
    let aoi = ctx.app.user("aoi").await;
    let asset_id = upload(&ctx, &aoi, fixture("Records.json"), "sha-cancel").await;
    let started = start(&ctx, &aoi, asset_id, false).await.unwrap();
    let cancelled = call(&ctx, &aoi, "CancelImport", &started.id).await.unwrap();
    assert_eq!(cancelled.status.as_known(), Some(ImportStatus::IMPORT_STATUS_CANCELLED));
    assert!(!asset_exists(&ctx, asset_id).await);
    assert_eq!(call(&ctx, &aoi, "CancelImport", &started.id).await.unwrap_err().reason, "IMPORT_FINISHED");
    // The job that comes late does nothing.
    ctx.geo.run_import(started.id.parse().unwrap()).await.unwrap();
    assert!(cells(&ctx, &aoi, &aoi).await.is_empty());

    let junk = upload(&ctx, &aoi, br#"{"Browser History": []}"#.to_vec(), "sha-junk").await;
    let started = start(&ctx, &aoi, junk, false).await.unwrap();
    ctx.geo.run_import(started.id.parse().unwrap()).await.unwrap();
    let failed = get(&ctx, &aoi, &started.id).await.unwrap();
    assert_eq!(failed.status.as_known(), Some(ImportStatus::IMPORT_STATUS_FAILED));
    assert_eq!(failed.error, "UNSUPPORTED_IMPORT_FORMAT");
    assert!(!asset_exists(&ctx, junk).await);
}

#[tokio::test]
async fn deleting_history_deletes_the_imported_part_of_it() {
    let ctx = start_with_defaults().await;
    let aoi = ctx.app.user("aoi").await;
    import(&ctx, &aoi, "Records.json", false).await;
    // Records.json has a 2019 part and a 2022 part.
    let request = DeleteHistoryRequest {
        from: tokuly_core::time::ts(chrono::DateTime::parse_from_rfc3339("2019-01-01T00:00:00Z").unwrap().to_utc()),
        to: tokuly_core::time::ts(chrono::DateTime::parse_from_rfc3339("2020-01-01T00:00:00Z").unwrap().to_utc()),
        include_footprints: true,
        ..Default::default()
    };
    let before = cells(&ctx, &aoi, &aoi).await.len();
    let _: DeleteHistoryResponse = ctx.history("DeleteHistory", &aoi, &request).await.unwrap();
    let after = cells(&ctx, &aoi, &aoi).await.len();
    assert!(after > 0 && after < before, "{before} → {after}");
}

/// The defaults, with the upload checks a test needs.
async fn start_with_defaults() -> Ctx {
    common::start().await
}
