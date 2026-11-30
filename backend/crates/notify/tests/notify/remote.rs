//! Replies and mentions from other servers: their notifications name the
//! interaction, so a post deleted or narrowed there takes only its own
//! notifications with it, and one edited there (a content warning added)
//! is quoted as it reads now — in the inbox, in a late request and in a
//! queued push.
use chrono::{DateTime, Utc};
use tokuly_core::outbound::{Localized, NOTIFY_TOPIC, NotificationRequest};
use tokuly_notify::consumer::{DropReason, RequestOutcome};
use tokuly_proto::common::SubjectType;
use tokuly_testkit::TestUser;
use uuid::Uuid;

use crate::common::*;

/// A reply to `note_id` from another server, as federation writes it,
/// quoting the version `edited_at` (`None`: never edited).
fn remote_reply(
    to: &TestUser,
    note_id: Uuid,
    interaction: Uuid,
    text: &str,
    edited_at: Option<DateTime<Utc>>,
) -> NotificationRequest {
    NotificationRequest::new(
        to.id,
        "note.remote_reply",
        Localized::same("返信"),
        Localized::same(text),
        "/fediverse/@bob@elsewhere.example",
    )
    .subject(SubjectType::SUBJECT_TYPE_NOTE, note_id)
    .data(remote_data(interaction, edited_at))
}

/// A mention from another server (no subject here).
fn remote_mention(to: &TestUser, interaction: Uuid, text: &str) -> NotificationRequest {
    NotificationRequest::new(
        to.id,
        "note.remote_mention",
        Localized::same("メンション"),
        Localized::same(text),
        "/fediverse/@bob@elsewhere.example",
    )
    .data(remote_data(interaction, None))
}

fn remote_data(interaction: Uuid, edited_at: Option<DateTime<Utc>>) -> serde_json::Value {
    serde_json::json!({
        "actor_url": "https://elsewhere.example/users/bob",
        "address": "@bob@elsewhere.example",
        "url": "https://elsewhere.example/@bob/1",
        "interaction_id": interaction,
        "edited_at": edited_at,
    })
}

/// Other notifications about the same note: a comment here and likes from
/// elsewhere (which name no interaction).
fn others_about(to: &TestUser, from: &TestUser, note_id: Uuid) -> [NotificationRequest; 2] {
    [
        NotificationRequest::new(to.id, "engagement.comment", Localized::same("コメント"), Localized::same("いいね!"), "/notes/1")
            .actor(from.id)
            .subject(SubjectType::SUBJECT_TYPE_NOTE, note_id)
            .data(serde_json::json!({ "comment_id": Uuid::now_v7(), "parent_id": null, "edited_at": null })),
        NotificationRequest::new(to.id, "note.remote_like", Localized::same("いいね"), Localized::same("@bob@elsewhere.example"), "/notes/1")
            .subject(SubjectType::SUBJECT_TYPE_NOTE, note_id)
            .collapse(format!("note.remote_like:{note_id}"))
            .data(serde_json::json!({ "actor_url": "https://elsewhere.example/users/bob", "address": "@bob@elsewhere.example", "url": "" })),
    ]
}

fn withdrawn(interaction: Uuid, user: &TestUser) -> tokuly_core::events::Event {
    event("federation.interaction.withdrawn", serde_json::json!({ "interaction_id": interaction, "user_id": user.id }))
}

fn edited(interaction: Uuid, user: &TestUser, body: &str, edited_at: DateTime<Utc>) -> tokuly_core::events::Event {
    event(
        "federation.interaction.edited",
        serde_json::json!({
            "interaction_id": interaction,
            "user_id": user.id,
            "body": { "ja": body, "en": body },
            "edited_at": edited_at,
        }),
    )
}

async fn bodies(ctx: &Ctx, user: &TestUser) -> Vec<(String, String)> {
    let mut bodies: Vec<_> = ctx.inbox(user).await.notifications.into_iter().map(|n| (n.kind, n.body)).collect();
    bodies.sort();
    bodies
}

#[tokio::test]
async fn a_post_deleted_or_narrowed_elsewhere_takes_only_its_own_notifications() {
    let ctx = start().await;
    let (owner, carol, dave) = (ctx.app.user("owner").await, ctx.app.user("carol").await, ctx.app.user("dave").await);
    let note_id = Uuid::now_v7();
    let (reply, mention) = (Uuid::now_v7(), Uuid::now_v7());
    ctx.deliver_to_inbox(&remote_reply(&owner, note_id, reply, "ひみつの話だよ", None)).await;
    ctx.deliver_to_inbox(&remote_mention(&carol, mention, "@carol ひみつの話だよ")).await;
    for other in others_about(&owner, &dave, note_id) {
        ctx.deliver_to_inbox(&other).await;
    }

    // Deleted there (or narrowed to followers): federation withdraws the
    // interactions, at least once.
    for event in [withdrawn(reply, &owner), withdrawn(reply, &owner), withdrawn(mention, &carol)] {
        ctx.notify.handle_event(event).await.unwrap();
    }

    assert_eq!(
        bodies(&ctx, &owner).await,
        [
            ("engagement.comment".to_owned(), "いいね!".to_owned()),
            ("note.remote_like".into(), "@bob@elsewhere.example".into())
        ],
        "the reply's excerpt is gone, the rest about the note stays"
    );
    assert!(bodies(&ctx, &carol).await.is_empty());

    // A request about it handled late is dropped.
    let late = request_event(&remote_reply(&owner, note_id, reply, "ひみつの話だよ", None));
    assert!(matches!(ctx.notify.handle_request(&late).await.unwrap(), RequestOutcome::Dropped(DropReason::Withdrawn)));
    assert_eq!(bodies(&ctx, &owner).await.len(), 2);
}

#[tokio::test]
async fn a_push_still_queued_for_a_withdrawn_reply_is_not_sent() {
    let ctx = start_insecure().await;
    let (owner, dave) = (ctx.app.user("owner").await, ctx.app.user("dave").await);
    let stub = Stub::accepting().await;
    let device = Subscription::new(&format!("{}/push/owner", stub.url));
    ctx.register(&owner, &device.request()).await;
    let (note_id, reply) = (Uuid::now_v7(), Uuid::now_v7());
    let reply_push = ctx.deliver_for_push(&remote_reply(&owner, note_id, reply, "ひみつの話だよ", None)).await;
    let [comment, _] = others_about(&owner, &dave, note_id);
    let comment_push = ctx.deliver_for_push(&comment).await;

    // Deleted there before the push service could be reached.
    ctx.notify.handle_event(withdrawn(reply, &owner)).await.unwrap();
    assert_eq!(ctx.notify.deliver_push(&reply_push).await.unwrap().delivered, 0);
    assert_eq!(
        ctx.notify.deliver_push(&comment_push).await.unwrap().delivered,
        1,
        "the comment on the note still goes"
    );
    let sent = stub.requests_to("/push/owner");
    assert_eq!(sent.len(), 1);
    assert_eq!(device.decrypt(&sent[0].body)["notification"]["body"], "いいね!");
}

#[tokio::test]
async fn a_content_warning_added_elsewhere_covers_the_quoted_text() {
    let ctx = start_insecure().await;
    let (owner, carol) = (ctx.app.user("owner").await, ctx.app.user("carol").await);
    let stub = Stub::accepting().await;
    let device = Subscription::new(&format!("{}/push/carol", stub.url));
    ctx.register(&carol, &device.request()).await;
    let (note_id, reply, mention) = (Uuid::now_v7(), Uuid::now_v7(), Uuid::now_v7());
    ctx.deliver_to_inbox(&remote_reply(&owner, note_id, reply, "犯人はヤス", None)).await;
    let mention_push = ctx.deliver_for_push(&remote_mention(&carol, mention, "@carol 犯人はヤス")).await;

    // The post gains a warning there: federation says what it shows now, at least once.
    let at = Utc::now() - chrono::Duration::seconds(10);
    for event in [
        edited(reply, &owner, "⚠️ ネタバレ", at),
        edited(reply, &owner, "⚠️ ネタバレ", at),
        edited(mention, &carol, "⚠️ ネタバレ", at),
    ] {
        ctx.notify.handle_event(event).await.unwrap();
    }
    assert_eq!(
        bodies(&ctx, &owner).await,
        [("note.remote_reply".to_owned(), "⚠️ ネタバレ".to_owned())],
        "one entry, the warning"
    );

    // An older revision handled late does not bring the text back.
    ctx.notify.handle_event(edited(reply, &owner, "犯人はヤス", at - chrono::Duration::seconds(5))).await.unwrap();
    assert_eq!(bodies(&ctx, &owner).await, [("note.remote_reply".to_owned(), "⚠️ ネタバレ".to_owned())]);

    // The push queued before it sends the warning.
    assert_eq!(ctx.notify.deliver_push(&mention_push).await.unwrap().delivered, 1);
    let sent = stub.requests_to("/push/carol");
    assert_eq!(device.decrypt(&sent[0].body)["notification"]["body"], "⚠️ ネタバレ");

    // A request from before the warning, handled after it, quotes the warning.
    let late = event_at(
        NOTIFY_TOPIC,
        remote_reply(&owner, note_id, reply, "犯人はヤス", None),
        at - chrono::Duration::seconds(1),
    );
    ctx.notify.handle_request(&late).await.unwrap();
    assert!(bodies(&ctx, &owner).await.iter().all(|(_, body)| body == "⚠️ ネタバレ"));
}
