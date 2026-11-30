//! Location history imports (#952, `ImportService`): an export is read
//! once, in the background, for its owner only.
//!
//! ```text
//! StartImport ─▶ geo_imports (QUEUED), the upload held, job `geo.import`
//!                      │
//!   run_import ────────▼───────────────────────────────────────────────────
//!     read the file (crate::import), fixes through the live footprint rule
//!     (crate::trail)                          ─▶ geo_import_cells (+ parents)
//!     visits and named waypoints              ─▶ geo_import_suggestions
//!     COMPLETED, with what it added; the owner is notified; the upload deleted
//! ```
//!
//! Who sees what:
//!
//! - **The owner** sees every import's cells: their own scratch map and
//!   totals add the unshared ones ([`Geo::own_import_cells`],
//!   [`Geo::own_import_totals`]).
//! - **Everyone else** reads `geo_cells` only, and only a *shared* import's
//!   cells are copied there ([`resync`]). An unshared import cannot leak
//!   through a query that forgets a filter: its cells are not in the table.
//! - **Nothing is announced**: no activity entries (so no feed cards and no
//!   quest XP), no new-region notifications, no realtime progress. Copied
//!   cells carry `uncovered_at` = now, so a viewer frozen by ghost mode never
//!   gets them.
//!
//! A cell reached live is a live footprint from then on (`uncover` clears
//! its `import_id`): undoing or unsharing an import leaves it.
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    io::{Read, Seek, SeekFrom},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::Duration,
};

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use tokuly_core::{
    outbound::{self, Localized, NotificationRequest},
    prelude::*,
    storage::Bucket,
};
use tokuly_media::assets;
use tokuly_proto::{
    geo::{Import, ImportFormat, ImportStatus, PlaceLabel, PlaceSuggestion, PlaceSuggestionSource},
    media::AssetPurpose,
};

use crate::{
    Geo,
    footprints::FootprintSnapshot,
    import::{self, Format, Item, Label, Stop},
    math,
    place_svc::suggestion_name,
    trail::Trail,
};

pub(crate) const JOB_IMPORT: &str = "geo.import";

#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct ImportJob {
    pub import_id: Uuid,
}

// `geo_imports.status` (`ImportStatus`).
const QUEUED: i16 = ImportStatus::IMPORT_STATUS_QUEUED as i16;
const READING: i16 = ImportStatus::IMPORT_STATUS_READING as i16;
const COMPLETED: i16 = ImportStatus::IMPORT_STATUS_COMPLETED as i16;
const FAILED: i16 = ImportStatus::IMPORT_STATUS_FAILED as i16;
const CANCELLED: i16 = ImportStatus::IMPORT_STATUS_CANCELLED as i16;
const UNDONE: i16 = ImportStatus::IMPORT_STATUS_UNDONE as i16;

// `geo_import_suggestions.state` (0 is offered).
pub(crate) const SUGGESTION_CONFIRMED: i16 = 1;
pub(crate) const SUGGESTION_DISMISSED: i16 = 2;

/// Imports one account may start a day (the same file again does not count).
const IMPORTS_PER_DAY: u32 = 5;
/// Positions one import reads at most, and new cells it keeps at most.
const MAX_POINTS: u64 = 50_000_000;
const MAX_CELLS: usize = 2_000_000;
/// Visits and spots one import reads at most.
const MAX_STAYS: usize = 500_000;
const MAX_SPOTS: usize = 20_000;
/// Place suggestions one import keeps, the most visited first.
const MAX_SUGGESTIONS: usize = 2_000;
/// Suggestions of imports listed at once.
const LISTED_SUGGESTIONS: i64 = 50;
/// A place without a name or a label is suggested after this many visits.
const MIN_VISITS: usize = 3;
/// Suggestions this close to one of the user's places are not made.
const NEAR_PLACE_M: f64 = 120.0;
/// Positions this far in the future are a broken clock.
const FUTURE_SLACK: chrono::Duration = chrono::Duration::days(1);
/// An import still queued or reading after this long has died with its job.
const STUCK_AFTER: chrono::Duration = chrono::Duration::hours(6);
/// Rows written per statement.
const WRITE_BATCH: usize = 5_000;
/// How often a running import reports progress (and notices a cancel).
const PROGRESS_EVERY: Duration = Duration::from_secs(2);

/// The media holder that keeps an upload while it is read.
fn holder(import_id: Uuid) -> String {
    format!("geo.import:{import_id}")
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub(crate) struct ImportRow {
    pub id: Uuid,
    pub user_id: Uuid,
    pub asset_id: Uuid,
    pub file_name: String,
    pub status: i16,
    pub formats: Vec<i16>,
    pub shared: bool,
    pub bytes_read: i64,
    pub bytes_total: i64,
    pub points_read: i64,
    pub points_used: i64,
    pub new_cell_count: i64,
    pub new_country_count: i32,
    pub new_admin1_count: i32,
    pub suggestion_count: i32,
    pub oldest_at: Option<DateTime<Utc>>,
    pub newest_at: Option<DateTime<Utc>>,
    pub error: String,
    pub created_at: DateTime<Utc>,
    pub finished_at: Option<DateTime<Utc>>,
}

const IMPORT_COLUMNS: &str = "id, user_id, asset_id, file_name, status, formats, shared, bytes_read, bytes_total, \
     points_read, points_used, new_cell_count, new_country_count, new_admin1_count, suggestion_count, oldest_at, \
     newest_at, error, created_at, finished_at";

impl ImportRow {
    pub(crate) fn to_proto(&self) -> Import {
        Import {
            id: self.id.to_string(),
            status: buffa::EnumValue::from(i32::from(self.status)),
            formats: self.formats.iter().map(|f| buffa::EnumValue::from(i32::from(*f))).collect(),
            shared: self.shared,
            file_name: self.file_name.clone(),
            bytes_read: self.bytes_read.min(self.bytes_total),
            bytes_total: self.bytes_total,
            points_read: self.points_read,
            points_used: self.points_used,
            new_cell_count: self.new_cell_count,
            new_country_count: self.new_country_count,
            new_admin1_count: self.new_admin1_count,
            suggestion_count: self.suggestion_count,
            oldest_at: opt_ts(self.oldest_at),
            newest_at: opt_ts(self.newest_at),
            error: self.error.clone(),
            created_at: ts(self.created_at),
            finished_at: opt_ts(self.finished_at),
            ..Default::default()
        }
    }

    fn running(&self) -> bool {
        matches!(self.status, QUEUED | READING)
    }
}

fn format_code(format: Format) -> i16 {
    (match format {
        Format::TakeoutRecords => ImportFormat::IMPORT_FORMAT_TAKEOUT_RECORDS,
        Format::TakeoutSemantic => ImportFormat::IMPORT_FORMAT_TAKEOUT_SEMANTIC,
        Format::TimelineAndroid => ImportFormat::IMPORT_FORMAT_TIMELINE_ANDROID,
        Format::TimelineIos => ImportFormat::IMPORT_FORMAT_TIMELINE_IOS,
        Format::Gpx => ImportFormat::IMPORT_FORMAT_GPX,
    }) as i16
}

/// Retires an offered suggestion of `user_id`'s (confirmed by a place, or
/// dismissed), in the caller's transaction. Someone else's suggestion is
/// answered like one that does not exist.
/// Errors: `SUGGESTION_NOT_FOUND`.
pub(crate) async fn retire_suggestion(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    user_id: Uuid,
    suggestion_id: Uuid,
    state: i16,
) -> AppResult<()> {
    let retired = sqlx::query(
        "UPDATE geo_import_suggestions s SET state = $3
         FROM geo_imports i
         WHERE s.id = $1 AND s.user_id = $2 AND s.state = 0 AND i.id = s.import_id AND i.status = 3",
    )
    .bind(suggestion_id)
    .bind(user_id)
    .bind(state)
    .execute(&mut **tx)
    .await?
    .rows_affected();
    ensure!(retired == 1, not_found, "SUGGESTION_NOT_FOUND", "no such place suggestion");
    Ok(())
}

/// Copies the cells of `user_id`'s shared, completed imports to `geo_cells`
/// and removes those of the others, then recomputes the totals. Returns
/// whether anything changed.
async fn resync(geo: &Geo, tx: &mut sqlx::Transaction<'_, sqlx::Postgres>, user_id: Uuid) -> AppResult<bool> {
    let removed = sqlx::query(
        "DELETE FROM geo_cells c WHERE c.user_id = $1 AND c.res = 9 AND c.import_id IS NOT NULL
           AND NOT EXISTS (SELECT 1 FROM geo_imports i WHERE i.id = c.import_id AND i.shared AND i.status = 3)",
    )
    .bind(user_id)
    .execute(&mut **tx)
    .await?
    .rows_affected();
    let added = sqlx::query(
        "INSERT INTO geo_cells (user_id, res, cell, lat, lng, first_at, country_id, admin1_id, import_id)
         SELECT DISTINCT ON (ic.cell) $1, 9, ic.cell, ic.lat, ic.lng, ic.first_at, ic.country_id, ic.admin1_id, ic.import_id
         FROM geo_import_cells ic JOIN geo_imports i ON i.id = ic.import_id
         WHERE ic.user_id = $1 AND ic.res = 9 AND i.shared AND i.status = 3
         ORDER BY ic.cell, ic.first_at
         ON CONFLICT DO NOTHING",
    )
    .bind(user_id)
    .execute(&mut **tx)
    .await?
    .rows_affected();
    if removed == 0 && added == 0 {
        return Ok(false);
    }
    // The totals live in `geo_users`, which an account without live footprints may not have yet.
    let audience = geo.ctx_of(user_id).await?.privacy.footprints_audience;
    sqlx::query("INSERT INTO geo_users (user_id, footprints_audience) VALUES ($1, $2) ON CONFLICT DO NOTHING")
        .bind(user_id)
        .bind(audience as i16)
        .execute(&mut **tx)
        .await?;
    geo.rebuild_footprints(tx, user_id).await?;
    Ok(true)
}

/// Removes what an import added that is still only its own: its cells and
/// the suggestions nobody acted on.
async fn discard(tx: &mut sqlx::Transaction<'_, sqlx::Postgres>, import_id: Uuid) -> AppResult<()> {
    sqlx::query("DELETE FROM geo_import_cells WHERE import_id = $1").bind(import_id).execute(&mut **tx).await?;
    sqlx::query("DELETE FROM geo_import_suggestions WHERE import_id = $1 AND state = 0")
        .bind(import_id)
        .execute(&mut **tx)
        .await?;
    Ok(())
}

// ───────────────────────────── Reading ─────────────────────────────

/// What a file gave, collected while it is read.
#[derive(Default)]
struct Collected {
    trail: Trail,
    /// New cells and when the export first had the user there.
    cells: HashMap<i64, DateTime<Utc>>,
    stays: Vec<import::Stay>,
    spots: Vec<import::Spot>,
    points_read: u64,
    points_used: u64,
    oldest: Option<DateTime<Utc>>,
    newest: Option<DateTime<Utc>>,
    /// A limit of the import stopped the reading.
    too_large: bool,
}

impl Collected {
    fn add(&mut self, item: Item, now: DateTime<Utc>) -> Result<(), Stop> {
        match item {
            Item::Fix(fix) => {
                self.points_read += 1;
                if self.points_read > MAX_POINTS {
                    self.too_large = true;
                    return Err(Stop);
                }
                if fix.at > now + FUTURE_SLACK {
                    return Ok(());
                }
                self.oldest = Some(self.oldest.map_or(fix.at, |t| t.min(fix.at)));
                self.newest = Some(self.newest.map_or(fix.at, |t| t.max(fix.at)));
                let cells = self.trail.push(fix.lat, fix.lng, fix.at.timestamp_millis(), fix.accuracy);
                if !cells.is_empty() {
                    self.points_used += 1;
                }
                for cell in cells {
                    let first = self.cells.entry(math::cell_to_db(cell)).or_insert(fix.at);
                    *first = (*first).min(fix.at);
                }
                if self.cells.len() > MAX_CELLS {
                    self.too_large = true;
                    return Err(Stop);
                }
            }
            Item::Stay(stay) => {
                if self.stays.len() == MAX_STAYS {
                    self.too_large = true;
                    return Err(Stop);
                }
                self.stays.push(stay);
            }
            Item::Spot(spot) => {
                if self.spots.len() < MAX_SPOTS {
                    self.spots.push(spot);
                }
            }
        }
        Ok(())
    }
}

/// Counts what is read of the file, for the progress shown.
struct Counted<R> {
    inner: R,
    read: Arc<AtomicU64>,
}

impl<R: Read> Read for Counted<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let read = self.inner.read(buf)?;
        self.read.fetch_add(read as u64, Ordering::Relaxed);
        Ok(read)
    }
}

impl<R: Seek> Seek for Counted<R> {
    fn seek(&mut self, pos: SeekFrom) -> std::io::Result<u64> {
        self.inner.seek(pos)
    }
}

/// A place an import suggests.
#[derive(Debug, Clone, PartialEq)]
struct Suggested {
    key: String,
    lat: f64,
    lng: f64,
    name: String,
    address: String,
    label: PlaceLabel,
    visit_count: usize,
    total_seconds: i64,
}

/// Groups visits and spots into places: by Google's place ID where there is
/// one, else by the resolution-11 cell (~25 m) they are in. A place is kept
/// when it has a name or a label, or was visited [`MIN_VISITS`] times.
fn suggestions(stays: &[import::Stay], spots: &[import::Spot]) -> Vec<Suggested> {
    fn key_of(place_id: Option<&str>, lat: f64, lng: f64) -> Option<String> {
        match place_id {
            Some(id) => Some(id.to_owned()),
            None => math::cell_at(lat, lng, h3o::Resolution::Eleven).map(|cell| format!("cell:{cell}")),
        }
    }
    fn label_of(label: Option<Label>) -> PlaceLabel {
        match label {
            Some(Label::Home) => PlaceLabel::PLACE_LABEL_HOME,
            Some(Label::Work) => PlaceLabel::PLACE_LABEL_WORK,
            None => PlaceLabel::PLACE_LABEL_UNSPECIFIED,
        }
    }
    let mut places: BTreeMap<String, Suggested> = BTreeMap::new();
    let mut merge = |lat: f64, lng: f64, hint: &import::PlaceHint, seconds: Option<i64>| {
        let Some(key) = key_of(hint.place_id.as_deref(), lat, lng) else { return };
        let place = places.entry(key.clone()).or_insert_with(|| Suggested {
            key,
            lat,
            lng,
            name: String::new(),
            address: String::new(),
            label: PlaceLabel::PLACE_LABEL_UNSPECIFIED,
            visit_count: 0,
            total_seconds: 0,
        });
        if place.name.is_empty() {
            place.name = hint.name.clone().unwrap_or_default();
        }
        if place.address.is_empty() {
            place.address = hint.address.clone().unwrap_or_default();
        }
        if place.label == PlaceLabel::PLACE_LABEL_UNSPECIFIED {
            place.label = label_of(hint.label);
        }
        if let Some(seconds) = seconds {
            place.visit_count += 1;
            place.total_seconds += seconds;
        }
    };
    for stay in stays {
        merge(stay.lat, stay.lng, &stay.place, Some((stay.departed - stay.arrived).num_seconds().max(0)));
    }
    for spot in spots {
        merge(spot.lat, spot.lng, &spot.place, None);
    }
    let mut kept: Vec<Suggested> = places
        .into_values()
        .filter(|p| !p.name.is_empty() || p.label != PlaceLabel::PLACE_LABEL_UNSPECIFIED || p.visit_count >= MIN_VISITS)
        .collect();
    kept.sort_by(|a, b| {
        b.visit_count.cmp(&a.visit_count).then(b.total_seconds.cmp(&a.total_seconds)).then(a.key.cmp(&b.key))
    });
    kept.truncate(MAX_SUGGESTIONS);
    kept
}

/// Why a read ended without a result.
enum Halt {
    /// The file: the import fails with this reason.
    File(&'static str),
    /// The import was cancelled while it was read.
    Cancelled,
    /// Infrastructure: the job tries again.
    Retry(AppError),
}

impl From<AppError> for Halt {
    fn from(error: AppError) -> Self {
        Self::Retry(error)
    }
}

impl From<sqlx::Error> for Halt {
    fn from(error: sqlx::Error) -> Self {
        Self::Retry(error.into())
    }
}

impl Geo {
    /// An import of `user_id`'s (someone else's is not found).
    /// Errors: `IMPORT_NOT_FOUND`.
    async fn own_import(&self, user_id: Uuid, import_id: &str) -> AppResult<ImportRow> {
        let import_id = parse_id(import_id)?;
        sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT {IMPORT_COLUMNS} FROM geo_imports WHERE id = $1 AND user_id = $2"
        )))
        .bind(import_id)
        .bind(user_id)
        .fetch_optional(&self.core.db)
        .await?
        .or_not_found("IMPORT_NOT_FOUND", "no such import")
    }

    pub(crate) async fn get_import(&self, user_id: Uuid, import_id: &str) -> AppResult<Import> {
        Ok(self.own_import(user_id, import_id).await?.to_proto())
    }

    pub(crate) async fn list_imports(
        &self,
        user_id: Uuid,
        page: Page,
    ) -> AppResult<(Vec<Import>, tokuly_proto::common::PageInfo)> {
        let cursor: Option<(DateTime<Utc>, Uuid)> = page.decode()?;
        let mut rows: Vec<ImportRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT {IMPORT_COLUMNS} FROM geo_imports
             WHERE user_id = $1 AND ($2::timestamptz IS NULL OR (created_at, id) < ($2, $3))
             ORDER BY created_at DESC, id DESC LIMIT $4"
        )))
        .bind(user_id)
        .bind(cursor.map(|c| c.0))
        .bind(cursor.map(|c| c.1))
        .bind(page.fetch())
        .fetch_all(&self.core.db)
        .await?;
        let info = page.finish(&mut rows, |row| (row.created_at, row.id));
        Ok((rows.iter().map(ImportRow::to_proto).collect(), info))
    }

    /// Starts reading an upload of `user_id`'s.
    /// Errors: the `ASSET_*` reasons, `IMPORT_RUNNING`, `RATE_LIMITED`.
    pub(crate) async fn start_import(&self, user_id: Uuid, asset_id: &str, shared: bool) -> AppResult<Import> {
        let core = &self.core;
        let asset_id = parse_id(asset_id)?;
        let upload =
            assets::require_ready(core, asset_id, user_id, &[AssetPurpose::ASSET_PURPOSE_LOCATION_IMPORT]).await?;
        // The same file again: the import that read it.
        if !upload.sha256.is_empty() {
            let done: Option<ImportRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
                "SELECT {IMPORT_COLUMNS} FROM geo_imports WHERE user_id = $1 AND sha256 = $2 AND status = 3
                 ORDER BY created_at DESC LIMIT 1"
            )))
            .bind(user_id)
            .bind(&upload.sha256)
            .fetch_optional(&core.db)
            .await?;
            if let Some(done) = done {
                assets::delete(core, asset_id, None).await?;
                return Ok(done.to_proto());
            }
        }
        core.cache
            .rate_limit(&format!("geo-import:{user_id}"), IMPORTS_PER_DAY, Duration::from_secs(24 * 3600))
            .await?;
        self.expire_stuck_imports(user_id).await?;

        let mut tx = core.db.begin().await?;
        let inserted: Result<ImportRow, sqlx::Error> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "INSERT INTO geo_imports (user_id, asset_id, file_name, sha256, shared, bytes_total)
             VALUES ($1, $2, $3, $4, $5, $6) RETURNING {IMPORT_COLUMNS}"
        )))
        .bind(user_id)
        .bind(asset_id)
        .bind(&upload.file_name)
        .bind(&upload.sha256)
        .bind(shared)
        .bind(upload.size_bytes)
        .fetch_one(&mut *tx)
        .await;
        let row = match inserted {
            Ok(row) => row,
            Err(sqlx::Error::Database(e)) if e.is_unique_violation() => {
                bail!(precondition, "IMPORT_RUNNING", "another import is still being read")
            }
            Err(e) => return Err(e.into()),
        };
        // The file must outlive the import's start, whatever its uploader does.
        assets::attach(&mut *tx, asset_id, &holder(row.id)).await?;
        tx.commit().await?;
        if let Err(error) = core.jobs.enqueue(JOB_IMPORT, &ImportJob { import_id: row.id }).await {
            self.end_import(row.id, FAILED, "INTERNAL").await?;
            return Err(error);
        }
        Ok(row.to_proto())
    }

    /// Imports whose job died (still queued or reading after
    /// [`STUCK_AFTER`]) fail, so that they stop blocking the next one.
    async fn expire_stuck_imports(&self, user_id: Uuid) -> AppResult<()> {
        let stuck: Vec<Uuid> = sqlx::query_scalar(
            "SELECT id FROM geo_imports WHERE user_id = $1 AND status IN (1, 2) AND created_at < now() - $2::interval",
        )
        .bind(user_id)
        .bind(format!("{} seconds", STUCK_AFTER.num_seconds()))
        .fetch_all(&self.core.db)
        .await?;
        for import_id in stuck {
            self.end_import(import_id, FAILED, "INTERNAL").await?;
        }
        Ok(())
    }

    /// Ends an import that did not complete (failed or cancelled): what it
    /// added goes, and so does the uploaded file.
    async fn end_import(&self, import_id: Uuid, status: i16, error: &str) -> AppResult<()> {
        let mut tx = self.core.db.begin().await?;
        let asset_id: Option<Uuid> = sqlx::query_scalar(
            "UPDATE geo_imports SET status = $2, error = $3, finished_at = now()
             WHERE id = $1 AND status IN (1, 2) RETURNING asset_id",
        )
        .bind(import_id)
        .bind(status)
        .bind(error)
        .fetch_optional(&mut *tx)
        .await?;
        discard(&mut tx, import_id).await?;
        tx.commit().await?;
        if let Some(asset_id) = asset_id {
            self.delete_upload(import_id, asset_id).await?;
        }
        Ok(())
    }

    /// The uploaded file is not kept once it has been read.
    async fn delete_upload(&self, import_id: Uuid, asset_id: Uuid) -> AppResult<()> {
        assets::detach(&self.core.db, asset_id, &holder(import_id)).await?;
        assets::delete(&self.core, asset_id, None).await?;
        Ok(())
    }

    /// Shows an import's cells to the footprints audience, or to its owner only.
    /// Errors: `IMPORT_NOT_FOUND`, `LOCATION_BUSY`.
    pub(crate) async fn set_import_shared(&self, user_id: Uuid, import_id: &str, shared: bool) -> AppResult<Import> {
        let row = self.own_import(user_id, import_id).await?;
        if row.shared == shared {
            return Ok(row.to_proto());
        }
        self.with_state(user_id, async |state| {
            let mut tx = self.core.db.begin().await?;
            sqlx::query("UPDATE geo_imports SET shared = $2 WHERE id = $1")
                .bind(row.id)
                .bind(shared)
                .execute(&mut *tx)
                .await?;
            let changed = resync(self, &mut tx, user_id).await?;
            tx.commit().await?;
            // Cells that left the shared map may be uncovered live again.
            if changed && !shared {
                state.recent_cells.clear();
            }
            Ok(())
        })
        .await?;
        Ok(self.own_import(user_id, import_id).await?.to_proto())
    }

    /// Stops an import that is queued or being read; what it added goes.
    /// Errors: `IMPORT_NOT_FOUND`, `IMPORT_FINISHED`.
    pub(crate) async fn cancel_import(&self, user_id: Uuid, import_id: &str) -> AppResult<Import> {
        let row = self.own_import(user_id, import_id).await?;
        ensure!(row.running(), precondition, "IMPORT_FINISHED", "the import has ended: undo it instead");
        // A job that is reading notices at its next step, and removes what it wrote since.
        self.end_import(row.id, CANCELLED, "").await?;
        Ok(self.own_import(user_id, import_id).await?.to_proto())
    }

    /// Removes what a completed import added. Cells reached live since then
    /// stay, and so do places made from its suggestions.
    /// Errors: `IMPORT_NOT_FOUND`, `IMPORT_RUNNING`, `LOCATION_BUSY`.
    pub(crate) async fn undo_import(&self, user_id: Uuid, import_id: &str) -> AppResult<Import> {
        let row = self.own_import(user_id, import_id).await?;
        ensure!(!row.running(), precondition, "IMPORT_RUNNING", "the import is still being read: cancel it instead");
        if row.status != COMPLETED {
            return Ok(row.to_proto());
        }
        self.with_state(user_id, async |state| {
            let mut tx = self.core.db.begin().await?;
            sqlx::query("UPDATE geo_imports SET status = $2 WHERE id = $1")
                .bind(row.id)
                .bind(UNDONE)
                .execute(&mut *tx)
                .await?;
            let changed = resync(self, &mut tx, user_id).await?;
            discard(&mut tx, row.id).await?;
            tx.commit().await?;
            if changed {
                state.recent_cells.clear();
            }
            Ok(())
        })
        .await?;
        Ok(self.own_import(user_id, import_id).await?.to_proto())
    }

    /// The `geo.import` job. Safe to run again: it reads the file from the
    /// start, and every write keeps what is already there.
    pub async fn run_import(&self, import_id: Uuid) -> AppResult<()> {
        let claimed: Option<ImportRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "UPDATE geo_imports SET status = 2, started_at = COALESCE(started_at, now())
             WHERE id = $1 AND status IN (1, 2) RETURNING {IMPORT_COLUMNS}"
        )))
        .bind(import_id)
        .fetch_optional(&self.core.db)
        .await?;
        let Some(import) = claimed else { return Ok(()) };
        match self.read_import(&import).await {
            Ok(()) => Ok(()),
            Err(Halt::File(reason)) => {
                tracing::info!(%import_id, reason, "location history import failed");
                self.end_import(import_id, FAILED, reason).await
            }
            Err(Halt::Cancelled) => self.end_import(import_id, CANCELLED, "").await,
            Err(Halt::Retry(error)) => Err(error),
        }
    }

    async fn read_import(&self, import: &ImportRow) -> Result<(), Halt> {
        let core = &self.core;
        let Some(upload) = assets::find(core, import.asset_id).await? else { return Err(Halt::File("INTERNAL")) };
        let dir =
            tempfile::tempdir().map_err(|e| AppError::internal(anyhow::anyhow!("import scratch directory: {e}")))?;
        let path = dir.path().join("export");
        let size = core.storage.download(Bucket::Private, &upload.original_key, &path).await?;

        // Read off the async threads, reporting progress, until done or cancelled.
        let read = Arc::new(AtomicU64::new(0));
        let points = Arc::new(AtomicU64::new(0));
        let cancelled = Arc::new(AtomicBool::new(false));
        let reading = {
            let (read, points, cancelled) = (read.clone(), points.clone(), cancelled.clone());
            tokio::task::spawn_blocking(move || -> Result<(Vec<Format>, Collected), import::Error> {
                let file = std::fs::File::open(&path).map_err(import::Error::Io)?;
                let mut collected = Collected::default();
                let now = Utc::now();
                let formats = import::read(Counted { inner: std::io::BufReader::new(file), read }, size, &mut |item| {
                    if cancelled.load(Ordering::Relaxed) {
                        return Err(Stop);
                    }
                    collected.add(item, now)?;
                    points.store(collected.points_read, Ordering::Relaxed);
                    Ok(())
                });
                match formats {
                    Ok(formats) => Ok((formats, collected)),
                    // The sink stopped for a limit, or for a cancel (told apart below).
                    Err(import::Error::Stopped) if !collected.too_large => Err(import::Error::Stopped),
                    Err(import::Error::Stopped) => Err(import::Error::TooLarge),
                    Err(error) => Err(error),
                }
            })
        };
        tokio::pin!(reading);
        let mut tick = tokio::time::interval(PROGRESS_EVERY);
        let outcome = loop {
            tokio::select! {
                outcome = &mut reading => break outcome,
                _ = tick.tick() => {
                    let status: Option<i16> = sqlx::query_scalar(
                        "UPDATE geo_imports SET bytes_read = $2, points_read = $3 WHERE id = $1 RETURNING status",
                    )
                    .bind(import.id)
                    .bind(read.load(Ordering::Relaxed) as i64)
                    .bind(points.load(Ordering::Relaxed) as i64)
                    .fetch_optional(&core.db)
                    .await?;
                    if status != Some(READING) {
                        cancelled.store(true, Ordering::Relaxed);
                    }
                }
            }
        };
        let (formats, collected) = match outcome.map_err(|e| AppError::internal(anyhow::anyhow!("import task: {e}")))? {
            Ok(done) => done,
            Err(import::Error::Stopped) => return Err(Halt::Cancelled),
            Err(import::Error::Io(error)) => {
                return Err(Halt::Retry(AppError::internal(anyhow::anyhow!("reading the export: {error}"))));
            }
            Err(error) => return Err(Halt::File(error.reason())),
        };
        drop(dir);

        self.write_import_cells(import, &collected).await?;
        let suggested = self.write_import_suggestions(import, &collected).await?;
        self.complete_import(import, &formats, &collected, size, suggested).await
    }

    /// Whether the import is still being read (it was not cancelled meanwhile).
    async fn still_reading(&self, import_id: Uuid) -> Result<(), Halt> {
        let status: Option<i16> = sqlx::query_scalar("SELECT status FROM geo_imports WHERE id = $1")
            .bind(import_id)
            .fetch_optional(&self.core.db)
            .await?;
        if status == Some(READING) { Ok(()) } else { Err(Halt::Cancelled) }
    }

    /// The import's cells with their regions, and their parents.
    async fn write_import_cells(&self, import: &ImportRow, collected: &Collected) -> Result<(), Halt> {
        let mut cells: Vec<(i64, DateTime<Utc>)> = collected.cells.iter().map(|(cell, at)| (*cell, *at)).collect();
        cells.sort_unstable();
        let mut parents: BTreeMap<(i16, i64), ((f64, f64), DateTime<Utc>)> = BTreeMap::new();
        for batch in cells.chunks(WRITE_BATCH) {
            self.still_reading(import.id).await?;
            let found: Vec<(i64, h3o::CellIndex, DateTime<Utc>)> =
                batch.iter().filter_map(|(id, at)| math::cell_from_db(*id).map(|cell| (*id, cell, *at))).collect();
            let centers: Vec<(i64, f64, f64)> = found
                .iter()
                .map(|(id, cell, _)| {
                    let (lat, lng) = math::cell_center(*cell);
                    (*id, lat, lng)
                })
                .collect();
            let regions = self.regions_of(&centers).await?;
            for (_, cell, at) in &found {
                for resolution in math::PARENT_RESOLUTIONS {
                    if let Some(parent) = cell.parent(resolution) {
                        let entry = parents
                            .entry((u8::from(resolution) as i16, math::cell_to_db(parent)))
                            .or_insert_with(|| (math::cell_center(parent), *at));
                        entry.1 = entry.1.min(*at);
                    }
                }
            }
            sqlx::query(
                "INSERT INTO geo_import_cells (import_id, user_id, res, cell, lat, lng, first_at, country_id, admin1_id, km2)
                 SELECT $1, $2, 9, t.cell, t.lat, t.lng, t.first_at, t.country_id, t.admin1_id, t.km2
                 FROM UNNEST($3::bigint[], $4::float8[], $5::float8[], $6::timestamptz[], $7::text[], $8::text[], $9::float8[])
                      AS t(cell, lat, lng, first_at, country_id, admin1_id, km2)
                 ON CONFLICT DO NOTHING",
            )
            .bind(import.id)
            .bind(import.user_id)
            .bind(centers.iter().map(|c| c.0).collect::<Vec<_>>())
            .bind(centers.iter().map(|c| c.1).collect::<Vec<_>>())
            .bind(centers.iter().map(|c| c.2).collect::<Vec<_>>())
            .bind(found.iter().map(|f| f.2).collect::<Vec<_>>())
            .bind(regions.iter().map(|r| r.country_id.clone()).collect::<Vec<_>>())
            .bind(regions.iter().map(|r| r.admin1_id.clone()).collect::<Vec<_>>())
            .bind(found.iter().map(|f| f.1.area_km2()).collect::<Vec<_>>())
            .execute(&self.core.db)
            .await?;
        }
        let parents: Vec<_> = parents.into_iter().collect();
        for batch in parents.chunks(WRITE_BATCH) {
            self.still_reading(import.id).await?;
            sqlx::query(
                "INSERT INTO geo_import_cells (import_id, user_id, res, cell, lat, lng, first_at)
                 SELECT $1, $2, t.res, t.cell, t.lat, t.lng, t.first_at
                 FROM UNNEST($3::smallint[], $4::bigint[], $5::float8[], $6::float8[], $7::timestamptz[]) AS t(res, cell, lat, lng, first_at)
                 ON CONFLICT DO NOTHING",
            )
            .bind(import.id)
            .bind(import.user_id)
            .bind(batch.iter().map(|((res, _), _)| *res).collect::<Vec<_>>())
            .bind(batch.iter().map(|((_, cell), _)| *cell).collect::<Vec<_>>())
            .bind(batch.iter().map(|(_, ((lat, _), _))| *lat).collect::<Vec<_>>())
            .bind(batch.iter().map(|(_, ((_, lng), _))| *lng).collect::<Vec<_>>())
            .bind(batch.iter().map(|(_, (_, at))| *at).collect::<Vec<_>>())
            .execute(&self.core.db)
            .await?;
        }
        Ok(())
    }

    /// The import's place suggestions, minus those at a place the user has.
    /// A place offered before keeps its state: a dismissed one is not offered again.
    async fn write_import_suggestions(&self, import: &ImportRow, collected: &Collected) -> Result<usize, Halt> {
        let places: Vec<(f64, f64)> = sqlx::query_as("SELECT lat, lng FROM geo_places WHERE owner_id = $1")
            .bind(import.user_id)
            .fetch_all(&self.core.db)
            .await?;
        let suggested: Vec<Suggested> = suggestions(&collected.stays, &collected.spots)
            .into_iter()
            .filter(|s| places.iter().all(|place| math::distance(*place, (s.lat, s.lng)) > NEAR_PLACE_M))
            .collect();
        self.still_reading(import.id).await?;
        sqlx::query(
            "INSERT INTO geo_import_suggestions (user_id, import_id, key, lat, lng, name, address, label, visit_count, total_seconds)
             SELECT $1, $2, t.key, t.lat, t.lng, t.name, t.address, t.label, t.visits, t.seconds
             FROM UNNEST($3::text[], $4::float8[], $5::float8[], $6::text[], $7::text[], $8::smallint[], $9::int[], $10::bigint[])
                  AS t(key, lat, lng, name, address, label, visits, seconds)
             ON CONFLICT (user_id, key) DO UPDATE SET
                 visit_count = GREATEST(geo_import_suggestions.visit_count, EXCLUDED.visit_count),
                 total_seconds = GREATEST(geo_import_suggestions.total_seconds, EXCLUDED.total_seconds),
                 name = CASE WHEN geo_import_suggestions.name = '' THEN EXCLUDED.name ELSE geo_import_suggestions.name END,
                 address = CASE WHEN geo_import_suggestions.address = '' THEN EXCLUDED.address ELSE geo_import_suggestions.address END,
                 label = CASE WHEN geo_import_suggestions.label = 0 THEN EXCLUDED.label ELSE geo_import_suggestions.label END",
        )
        .bind(import.user_id)
        .bind(import.id)
        .bind(suggested.iter().map(|s| s.key.clone()).collect::<Vec<_>>())
        .bind(suggested.iter().map(|s| s.lat).collect::<Vec<_>>())
        .bind(suggested.iter().map(|s| s.lng).collect::<Vec<_>>())
        .bind(suggested.iter().map(|s| s.name.clone()).collect::<Vec<_>>())
        .bind(suggested.iter().map(|s| s.address.clone()).collect::<Vec<_>>())
        .bind(suggested.iter().map(|s| s.label as i16).collect::<Vec<_>>())
        .bind(suggested.iter().map(|s| s.visit_count.min(i32::MAX as usize) as i32).collect::<Vec<_>>())
        .bind(suggested.iter().map(|s| s.total_seconds).collect::<Vec<_>>())
        .execute(&self.core.db)
        .await?;
        Ok(suggested.len())
    }

    /// Marks the import completed with what it added, shares it if asked,
    /// tells the owner, and deletes the file.
    async fn complete_import(
        &self,
        import: &ImportRow,
        formats: &[Format],
        collected: &Collected,
        size: u64,
        suggested: usize,
    ) -> Result<(), Halt> {
        let user_id = import.user_id;
        let completed = self
            .with_state(user_id, async |_state| {
                let mut tx = self.core.db.begin().await?;
                let status: Option<i16> = sqlx::query_scalar("SELECT status FROM geo_imports WHERE id = $1 FOR UPDATE")
                    .bind(import.id)
                    .fetch_optional(&mut *tx)
                    .await?;
                if status != Some(READING) {
                    return Ok(None);
                }
                // New to the user: not on their map, nor in another import of theirs.
                let new_cells: Vec<(String, String)> = sqlx::query_as(
                    "SELECT ic.country_id, ic.admin1_id FROM geo_import_cells ic
                     WHERE ic.import_id = $1 AND ic.res = 9
                       AND NOT EXISTS (SELECT 1 FROM geo_cells c WHERE c.user_id = $2 AND c.res = 9 AND c.cell = ic.cell)
                       AND NOT EXISTS (SELECT 1 FROM geo_import_cells o JOIN geo_imports i ON i.id = o.import_id
                                       WHERE o.user_id = $2 AND o.res = 9 AND o.cell = ic.cell AND o.import_id <> $1 AND i.status = 3)",
                )
                .bind(import.id)
                .bind(user_id)
                .fetch_all(&mut *tx)
                .await?;
                let known: HashSet<String> = sqlx::query_scalar(
                    "SELECT region_id FROM geo_region_stats WHERE user_id = $1
                     UNION SELECT o.country_id FROM geo_import_cells o JOIN geo_imports i ON i.id = o.import_id
                           WHERE o.user_id = $1 AND o.res = 9 AND o.import_id <> $2 AND i.status = 3
                     UNION SELECT o.admin1_id FROM geo_import_cells o JOIN geo_imports i ON i.id = o.import_id
                           WHERE o.user_id = $1 AND o.res = 9 AND o.import_id <> $2 AND i.status = 3",
                )
                .bind(user_id)
                .bind(import.id)
                .fetch_all(&mut *tx)
                .await?
                .into_iter()
                .collect();
                let fresh = |ids: Vec<&String>| ids.into_iter().filter(|id| !id.is_empty() && !known.contains(*id)).collect::<HashSet<_>>().len() as i32;
                let new_countries = fresh(new_cells.iter().map(|(country, _)| country).collect());
                let new_admin1s = fresh(new_cells.iter().map(|(_, admin1)| admin1).collect());

                let mut codes: Vec<i16> = formats.iter().copied().map(format_code).collect();
                codes.sort_unstable();
                codes.dedup();
                let row: ImportRow = sqlx::query_as(sqlx::AssertSqlSafe(format!(
                    "UPDATE geo_imports SET status = 3, formats = $2, bytes_read = $3, points_read = $4, points_used = $5,
                         new_cell_count = $6, new_country_count = $7, new_admin1_count = $8, suggestion_count = $9,
                         oldest_at = $10, newest_at = $11, finished_at = now()
                     WHERE id = $1 RETURNING {IMPORT_COLUMNS}"
                )))
                .bind(import.id)
                .bind(&codes)
                .bind(size as i64)
                .bind(collected.points_read as i64)
                .bind(collected.points_used as i64)
                .bind(new_cells.len() as i64)
                .bind(new_countries)
                .bind(new_admin1s)
                .bind(suggested as i32)
                .bind(collected.oldest)
                .bind(collected.newest)
                .fetch_one(&mut *tx)
                .await?;
                if row.shared {
                    resync(self, &mut tx, user_id).await?;
                }
                // To the owner alone: an import is never news for friends.
                let (title, body) = completed_copy(&row);
                let notification = NotificationRequest::new(user_id, "geo.import_completed", title, body, "/footprints")
                    .collapse(format!("geo.import_completed:{}", row.id))
                    .data(serde_json::json!({ "import_id": row.id }));
                outbound::notify(&mut *tx, &notification).await?;
                tx.commit().await?;
                Ok(Some(row))
            })
            .await?;
        match completed {
            Some(row) => {
                self.delete_upload(row.id, row.asset_id).await?;
                Ok(())
            }
            None => Err(Halt::Cancelled),
        }
    }

    /// The offered suggestions of the user's completed imports.
    pub(crate) async fn import_suggestions(&self, user_id: Uuid, ja: bool) -> AppResult<Vec<PlaceSuggestion>> {
        let rows: Vec<(Uuid, Uuid, f64, f64, String, String, i16, i32, i64)> = sqlx::query_as(
            "SELECT s.id, s.import_id, s.lat, s.lng, s.name, s.address, s.label, s.visit_count, s.total_seconds
             FROM geo_import_suggestions s JOIN geo_imports i ON i.id = s.import_id
             WHERE s.user_id = $1 AND s.state = 0 AND i.status = 3
             ORDER BY s.visit_count DESC, s.total_seconds DESC, s.id LIMIT $2",
        )
        .bind(user_id)
        .bind(LISTED_SUGGESTIONS)
        .fetch_all(&self.core.db)
        .await?;
        Ok(rows
            .into_iter()
            .map(|(id, import_id, lat, lng, name, address, label, visit_count, total_seconds)| {
                let label = buffa::EnumValue::<PlaceLabel>::from(i32::from(label))
                    .as_known()
                    .unwrap_or(PlaceLabel::PLACE_LABEL_UNSPECIFIED);
                let suggested_name = if name.is_empty() {
                    let locality = crate::geocode::Gazetteer::shared()
                        .nearest(lat, lng)
                        .map(|found| found.locality(ja).to_owned())
                        .unwrap_or_default();
                    suggestion_name(label, &locality, ja)
                } else {
                    name
                };
                PlaceSuggestion {
                    center: math::lat_lng(lat, lng).into(),
                    suggested_name,
                    suggested_label: label.into(),
                    visit_count,
                    total_seconds,
                    source: PlaceSuggestionSource::PLACE_SUGGESTION_SOURCE_IMPORT.into(),
                    id: id.to_string(),
                    import_id: import_id.to_string(),
                    address,
                    ..Default::default()
                }
            })
            .collect())
    }

    /// The owner's own cells of unshared imports in a viewport at a
    /// resolution (shared ones are in `geo_cells` already).
    pub(crate) async fn own_import_cells(
        &self,
        user_id: Uuid,
        resolution: i16,
        (south, north): (f64, f64),
        (west, east): (f64, f64),
        crossing: bool,
        limit: i64,
    ) -> AppResult<Vec<i64>> {
        Ok(sqlx::query_scalar(
            "SELECT DISTINCT ic.cell FROM geo_import_cells ic JOIN geo_imports i ON i.id = ic.import_id
             WHERE ic.user_id = $1 AND ic.res = $2 AND i.status = 3 AND NOT i.shared
               AND ic.lat BETWEEN $3 AND $4
               AND CASE WHEN $7 THEN (ic.lng >= $5 OR ic.lng <= $6) ELSE ic.lng BETWEEN $5 AND $6 END
             ORDER BY ic.cell LIMIT $8",
        )
        .bind(user_id)
        .bind(resolution)
        .bind(south)
        .bind(north)
        .bind(west)
        .bind(east)
        .bind(crossing)
        .bind(limit)
        .fetch_all(&self.core.db)
        .await?)
    }

    /// Adds the owner's cells of unshared imports that are not on their
    /// shared map to their totals.
    pub(crate) async fn own_import_totals(&self, user_id: Uuid, snapshot: &mut FootprintSnapshot) -> AppResult<()> {
        let rows: Vec<(String, i64, f64)> = sqlx::query_as(
            "WITH private AS (
                 SELECT DISTINCT ON (ic.cell) ic.cell, ic.country_id, ic.admin1_id, ic.km2
                 FROM geo_import_cells ic JOIN geo_imports i ON i.id = ic.import_id
                 WHERE ic.user_id = $1 AND ic.res = 9 AND i.status = 3 AND NOT i.shared
                   AND NOT EXISTS (SELECT 1 FROM geo_cells c WHERE c.user_id = $1 AND c.res = 9 AND c.cell = ic.cell)
                 ORDER BY ic.cell
             )
             SELECT r.region_id, count(*), COALESCE(sum(p.km2), 0)::float8
             FROM private p CROSS JOIN LATERAL (VALUES ('*'), (p.country_id), (p.admin1_id)) AS r(region_id)
             WHERE r.region_id <> ''
             GROUP BY r.region_id",
        )
        .bind(user_id)
        .fetch_all(&self.core.db)
        .await?;
        let mut regions: BTreeMap<String, (i64, f64)> =
            snapshot.regions.drain(..).map(|(id, cells, km2)| (id, (cells, km2))).collect();
        for (region_id, cells, km2) in rows {
            if region_id == "*" {
                snapshot.cells += cells;
                snapshot.km2 += km2;
            } else {
                let entry = regions.entry(region_id).or_default();
                entry.0 += cells;
                entry.1 += km2;
            }
        }
        snapshot.regions = regions.into_iter().map(|(id, (cells, km2))| (id, cells, km2)).collect();
        Ok(())
    }

    /// Deletes the imported cells first reached in a time range (with the
    /// rest of the history in it), and recomputes the imports' parents.
    pub(crate) async fn delete_import_cells(
        &self,
        tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
        user_id: Uuid,
        from: DateTime<Utc>,
        to: DateTime<Utc>,
    ) -> AppResult<()> {
        let removed = sqlx::query(
            "DELETE FROM geo_import_cells WHERE user_id = $1 AND res = 9 AND first_at >= $2 AND first_at < $3",
        )
        .bind(user_id)
        .bind(from)
        .bind(to)
        .execute(&mut **tx)
        .await?
        .rows_affected();
        if removed == 0 {
            return Ok(());
        }
        let cells: Vec<(Uuid, i64, DateTime<Utc>)> =
            sqlx::query_as("SELECT import_id, cell, first_at FROM geo_import_cells WHERE user_id = $1 AND res = 9")
                .bind(user_id)
                .fetch_all(&mut **tx)
                .await?;
        let mut parents: BTreeMap<(Uuid, i16, i64), ((f64, f64), DateTime<Utc>)> = BTreeMap::new();
        for (import_id, cell, first_at) in cells {
            let Some(cell) = math::cell_from_db(cell) else { continue };
            for resolution in math::PARENT_RESOLUTIONS {
                if let Some(parent) = cell.parent(resolution) {
                    let entry = parents
                        .entry((import_id, u8::from(resolution) as i16, math::cell_to_db(parent)))
                        .or_insert_with(|| (math::cell_center(parent), first_at));
                    entry.1 = entry.1.min(first_at);
                }
            }
        }
        sqlx::query("DELETE FROM geo_import_cells WHERE user_id = $1 AND res <> 9")
            .bind(user_id)
            .execute(&mut **tx)
            .await?;
        let parents: Vec<_> = parents.into_iter().collect();
        for batch in parents.chunks(WRITE_BATCH) {
            sqlx::query(
                "INSERT INTO geo_import_cells (import_id, user_id, res, cell, lat, lng, first_at)
                 SELECT t.import_id, $1, t.res, t.cell, t.lat, t.lng, t.first_at
                 FROM UNNEST($2::uuid[], $3::smallint[], $4::bigint[], $5::float8[], $6::float8[], $7::timestamptz[])
                      AS t(import_id, res, cell, lat, lng, first_at)",
            )
            .bind(user_id)
            .bind(batch.iter().map(|((import_id, _, _), _)| *import_id).collect::<Vec<_>>())
            .bind(batch.iter().map(|((_, res, _), _)| *res).collect::<Vec<_>>())
            .bind(batch.iter().map(|((_, _, cell), _)| *cell).collect::<Vec<_>>())
            .bind(batch.iter().map(|(_, ((lat, _), _))| *lat).collect::<Vec<_>>())
            .bind(batch.iter().map(|(_, ((_, lng), _))| *lng).collect::<Vec<_>>())
            .bind(batch.iter().map(|(_, (_, at))| *at).collect::<Vec<_>>())
            .execute(&mut **tx)
            .await?;
        }
        Ok(())
    }
}

/// The owner's notification when an import is done.
fn completed_copy(row: &ImportRow) -> (Localized, Localized) {
    let cells = row.new_cell_count;
    let title = Localized::new("インポートが終わったよ!", "Your import is done!");
    let body = match (cells, row.new_country_count) {
        (0, _) => Localized::new("新しいマスはなかったよ。", "No new hexes this time."),
        (cells, 0) => Localized::new(format!("新しく {cells} マスを解放!"), format!("{cells} new hexes uncovered!")),
        (cells, countries) => Localized::new(
            format!("新しく {cells} マス・{countries} か国を解放!"),
            format!("{cells} new hexes in {countries} new countries!"),
        ),
    };
    (title, body)
}

#[cfg(test)]
mod tests {
    use chrono::TimeZone;

    use super::*;
    use crate::import::{PlaceHint, Spot, Stay};

    fn stay(lat: f64, lng: f64, hours: i64, place: PlaceHint) -> Stay {
        let arrived = Utc.with_ymd_and_hms(2021, 3, 6, 0, 0, 0).unwrap();
        Stay { lat, lng, arrived, departed: arrived + chrono::Duration::hours(hours), place }
    }

    #[test]
    fn visits_of_one_place_are_one_suggestion() {
        let station = |name: Option<&str>| PlaceHint {
            name: name.map(str::to_owned),
            place_id: Some("ChIJ-station".into()),
            ..PlaceHint::default()
        };
        let stays = [stay(35.6812, 139.7671, 1, station(Some("東京駅"))), stay(35.6813, 139.7672, 2, station(None))];
        let suggested = suggestions(&stays, &[]);
        assert_eq!(suggested.len(), 1);
        assert_eq!(suggested[0].name, "東京駅");
        assert_eq!(suggested[0].visit_count, 2);
        assert_eq!(suggested[0].total_seconds, 3 * 3600);
    }

    #[test]
    fn an_unnamed_place_needs_three_visits_a_named_or_labelled_one_none() {
        let unnamed = PlaceHint { place_id: Some("ChIJ-somewhere".into()), ..PlaceHint::default() };
        let twice = [stay(35.70, 139.70, 1, unnamed.clone()), stay(35.70, 139.70, 1, unnamed.clone())];
        assert!(suggestions(&twice, &[]).is_empty());
        let thrice = [twice[0].clone(), twice[1].clone(), stay(35.70, 139.70, 1, unnamed)];
        assert_eq!(suggestions(&thrice, &[]).len(), 1);

        let home = PlaceHint { label: Some(Label::Home), ..PlaceHint::default() };
        let spot = Spot { lat: 35.71, lng: 139.77, place: home };
        let suggested = suggestions(&[], &[spot]);
        assert_eq!(suggested.len(), 1);
        assert_eq!(suggested[0].label, PlaceLabel::PLACE_LABEL_HOME);
        assert!(suggested[0].key.starts_with("cell:"), "no place ID: keyed by its cell");
    }

    #[test]
    fn the_most_visited_come_first() {
        let named =
            |name: &str| PlaceHint { name: Some(name.into()), place_id: Some(name.into()), ..PlaceHint::default() };
        let stays =
            [stay(35.0, 139.0, 1, named("a")), stay(35.1, 139.1, 1, named("b")), stay(35.1, 139.1, 1, named("b"))];
        let suggested = suggestions(&stays, &[]);
        assert_eq!(suggested.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["b", "a"]);
    }

    #[test]
    fn collecting_stops_at_the_cell_limit_and_skips_the_future() {
        let mut collected = Collected::default();
        let now = Utc.with_ymd_and_hms(2026, 1, 1, 0, 0, 0).unwrap();
        let future = import::Fix { lat: 35.68, lng: 139.76, at: now + chrono::Duration::days(2), accuracy: None };
        collected.add(Item::Fix(future), now).unwrap();
        assert!(collected.cells.is_empty() && collected.points_read == 1);
        let past = import::Fix { lat: 35.68, lng: 139.76, at: now - chrono::Duration::days(2), accuracy: Some(10.0) };
        collected.add(Item::Fix(past), now).unwrap();
        assert_eq!(collected.cells.len(), 1);
        assert_eq!(collected.oldest, Some(past.at));
    }
}
