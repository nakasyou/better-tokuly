//! Who may raid a channel, and how often it may be raided (#978).
//!
//! A channel takes raids from everyone (the default), from its streamer's
//! friends only, or from nobody (`live_channel_settings.raid_policy`), and
//! at most `TOKULY_LIVE_RAIDS_RECEIVED_PER_HOUR` in an hour, counted from
//! the streams that ended by raiding it. Raids into one channel are taken
//! one at a time ([`hold`]), so the count is exact under concurrency.
use buffa::Enumeration as _;
use tokuly_core::prelude::*;
use tokuly_proto::live::RaidPolicy;
use tokuly_social::graph;

use crate::streams::Tx;

/// Whose raids `channel_id` takes. A channel that never said takes everyone's.
pub async fn policy(core: &Core, channel_id: Uuid) -> AppResult<RaidPolicy> {
    let stored: Option<i32> = sqlx::query_scalar("SELECT raid_policy FROM live_channel_settings WHERE channel_id = $1")
        .bind(channel_id)
        .fetch_optional(&core.db)
        .await?;
    Ok(stored.and_then(RaidPolicy::from_i32).unwrap_or(RaidPolicy::RAID_POLICY_EVERYONE))
}

/// Keeps `policy` for the channel (`owner_id` is its streamer).
pub async fn set_policy(core: &Core, channel_id: Uuid, owner_id: Uuid, policy: RaidPolicy) -> AppResult<()> {
    sqlx::query(
        "INSERT INTO live_channel_settings (channel_id, owner_id, raid_policy) VALUES ($1, $2, $3)
         ON CONFLICT (channel_id) DO UPDATE SET raid_policy = EXCLUDED.raid_policy, updated_at = now()",
    )
    .bind(channel_id)
    .bind(owner_id)
    .bind(policy as i32)
    .execute(&core.db)
    .await?;
    Ok(())
}

/// The right to take one raid into `channel_id`: a transaction holding the
/// channel's advisory lock, so raids into the channel wait for one another.
/// Count in it ([`check_count`]) and end the raiding stream in it
/// (`Live::finish_in` writes `raid_target_id` and `ended_at`): its commit
/// lets go of the lock with the raid on record, so the next raid's count,
/// taken once it has the lock, includes this one. One connection does it
/// all: a raid waiting for the lock never keeps the one holding it from
/// finishing. Dropped without a commit (the raid was refused or failed),
/// it rolls back and lets go of the lock.
pub async fn hold(core: &Core, channel_id: Uuid) -> AppResult<Tx<'static>> {
    let mut tx = core.db.begin().await?;
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1, 0))")
        .bind(format!("live:raid:{}", channel_id.simple()))
        .execute(&mut *tx)
        .await?;
    Ok(tx)
}

/// Refuses a raid by `raider` (a streamer) into a stream of `channel_id`,
/// owned by `owner_id`, when the channel does not take raids from them
/// (`RAID_REFUSED`).
pub async fn check_policy(core: &Core, channel_id: Uuid, owner_id: Uuid, raider: Uuid) -> AppResult<()> {
    let allowed = match policy(core, channel_id).await? {
        RaidPolicy::RAID_POLICY_NOBODY => false,
        RaidPolicy::RAID_POLICY_FRIENDS => graph::are_friends(core, owner_id, raider).await?,
        _ => true,
    };
    ensure!(allowed, precondition, "RAID_REFUSED", "this channel does not take raids from you");
    Ok(())
}

/// Refuses a raid into `channel_id` once it took `per_hour` in the last
/// hour (`RAID_LIMIT_REACHED`). Counted in the channel's [`hold`], so that
/// raids at the same moment are counted one after the other.
pub async fn check_count(hold: &mut Tx<'_>, channel_id: Uuid, per_hour: i32) -> AppResult<()> {
    let received: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM live_streams s JOIN live_streams t ON t.id = s.raid_target_id
          WHERE t.channel_id = $1 AND s.ended_at > now() - interval '1 hour'",
    )
    .bind(channel_id)
    .fetch_one(&mut **hold)
    .await?;
    ensure!(
        received < i64::from(per_hour),
        rate_limited,
        "RAID_LIMIT_REACHED",
        "this channel was raided as often as it takes in an hour"
    );
    Ok(())
}
