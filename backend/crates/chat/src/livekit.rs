//! LiveKit for calls: the deployment the chat settings name, and what a
//! call's token and room are. Tokens, room calls and their errors come from
//! [`tokuly_core::livekit`] (LiveKit's server SDK).
use std::time::Duration;

use tokuly_core::{
    livekit::{CreateRoomOptions, LiveKit, VideoGrants, proto},
    prelude::*,
};

use crate::ChatConfig;

/// How long a join token can be used to connect. Once connected, LiveKit
/// keeps the session alive by itself. A token cannot be revoked, so this is
/// also how long someone who lost their place in a call could connect again
/// before the reconciliation puts them out: clients connect right away.
pub const JOIN_TOKEN_TTL: Duration = Duration::from_secs(120);
/// Seconds LiveKit keeps a room nobody has joined yet.
const EMPTY_ROOM_TIMEOUT_SECONDS: u32 = 300;

/// The calls' LiveKit deployment; `None` when calls are not configured.
pub fn from_config(cfg: &ChatConfig) -> anyhow::Result<Option<LiveKit>> {
    if !cfg.calls_enabled() {
        return Ok(None);
    }
    LiveKit::new(&cfg.livekit_url, &cfg.livekit_public_url, &cfg.livekit_api_key, &cfg.livekit_api_secret).map(Some)
}

/// What a call member may do in the call's room: talk, show their camera
/// or screen, and send data; never administer the room.
pub fn join_grants(room: &str) -> VideoGrants {
    VideoGrants {
        room: room.to_owned(),
        room_join: true,
        can_publish: Some(true),
        can_subscribe: Some(true),
        can_publish_data: Some(true),
        can_update_own_metadata: Some(false),
        ..Default::default()
    }
}

/// A token that lets `identity` join `room`, publish and subscribe.
pub fn join_token(livekit: &LiveKit, room: &str, identity: &str, name: &str) -> AppResult<String> {
    livekit.token(|token| {
        token.with_identity(identity).with_name(name).with_grants(join_grants(room)).with_ttl(JOIN_TOKEN_TTL)
    })
}

/// Creates a call's room (or returns the existing one of that name).
pub async fn create_room(livekit: &LiveKit, room: &str, max_participants: u32) -> AppResult<proto::Room> {
    let options =
        CreateRoomOptions { empty_timeout: EMPTY_ROOM_TIMEOUT_SECONDS, max_participants, ..Default::default() };
    livekit.create_room(room, options).await
}

/// Identities connected to a room. Empty when nobody is connected, which
/// is also what a room that no longer exists looks like.
pub async fn connected(livekit: &LiveKit, room: &str) -> AppResult<Vec<String>> {
    Ok(livekit.list_participants(room).await?.into_iter().map(|participant| participant.identity).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECRET: &str = "a-secret-of-at-least-thirty-two-characters";

    fn livekit() -> LiveKit {
        let cfg = ChatConfig {
            livekit_url: "http://127.0.0.1:7880/".into(),
            livekit_public_url: "ws://127.0.0.1:7880".into(),
            livekit_api_key: "devkey".into(),
            livekit_api_secret: SECRET.into(),
            ..Default::default()
        };
        from_config(&cfg).unwrap().expect("calls are configured")
    }

    #[test]
    fn calls_need_configuration() {
        assert!(from_config(&ChatConfig::default()).unwrap().is_none());
        assert_eq!(livekit().public_url().unwrap(), "ws://127.0.0.1:7880");
    }

    #[test]
    fn join_tokens_carry_identity_and_the_room_grant() {
        let livekit = livekit();
        let token = join_token(&livekit, "call-123", "user-1", "たろう").unwrap();
        let claims = livekit.decode_token(&token).unwrap();
        assert_eq!((claims.iss.as_str(), claims.sub.as_str(), claims.name.as_str()), ("devkey", "user-1", "たろう"));
        assert_eq!(claims.video, join_grants("call-123"));
        assert!(claims.video.room_join && claims.video.can_publish() && claims.video.can_subscribe());
        assert!(!claims.video.room_admin && !claims.video.room_create && !claims.video.room_list);
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
        let lifetime = claims.exp as u64 - now;
        assert!(
            (JOIN_TOKEN_TTL.as_secs() - 5..=JOIN_TOKEN_TTL.as_secs()).contains(&lifetime),
            "expires in two minutes, got {lifetime}s"
        );
    }

    #[test]
    fn tokens_are_signed_with_the_api_secret() {
        let token = join_token(&livekit(), "call-123", "user-1", "").unwrap();
        let stranger =
            LiveKit::new("http://127.0.0.1:7880", "ws://x", "devkey", "another-secret-of-at-least-thirty-two-chars")
                .unwrap();
        assert!(stranger.decode_token(&token).is_err());
    }
}
