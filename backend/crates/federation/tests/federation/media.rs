//! Pictures from other servers (through the image proxy, never hot-linked),
//! reporting an account elsewhere, NodeInfo.
use serde_json::{Value, json};
use tokuly_core::events::Event;
use tokuly_proto::common::SubjectType;
use uuid::Uuid;

use crate::common::*;

/// A URL of this server's image proxy, not of the other server.
fn proxied(url: &Value, remote: &Remote) {
    let url = url.as_str().unwrap_or_default();
    assert!(url.contains("/media/link-image/"), "{url}");
    assert!(!url.contains(&remote.host()), "the other server's address is not handed out: {url}");
}

#[tokio::test]
async fn avatars_and_pictures_come_through_the_proxy() {
    let ctx = start().await;
    let remote = Remote::start().await;
    let yui = ctx.federating("yui").await;
    let found = ctx.rpc("LookUpRemoteAccount", Some(&yui), json!({ "address": remote.actor("bob") })).await.unwrap();
    proxied(&found["account"]["avatar"]["url"], &remote);
    assert!(Uuid::parse_str(found["account"]["id"].as_str().unwrap()).is_ok());

    ctx.follow_accepted(&yui, &remote, "bob").await;
    let mut note = remote.note("bob", "<p>写真だよ</p>");
    let picture = |n: u32| {
        json!({ "type": "Document", "mediaType": "image/jpeg", "url": format!("http://{}/media/{n}.jpg", remote.host()),
                "name": format!("写真{n}\u{202E}"), "width": 1200, "height": 800 })
    };
    note["attachment"] = json!([
        picture(1),
        { "type": "Document", "mediaType": "video/mp4", "url": format!("http://{}/media/v.mp4", remote.host()) },
        picture(2), picture(3), picture(4), picture(5),
        // Not a web address: not taken.
        { "type": "Image", "url": "javascript:alert(1)" },
    ]);
    ctx.send(remote.signed("bob", "/ap/inbox", &remote.activity("bob", "Create", &note))).await;
    let post = &ctx.timeline(&yui).await[0];
    proxied(&post["author"]["avatar"]["url"], &remote);
    let images = post["remote"]["images"].as_array().unwrap();
    assert_eq!(images.len(), 4, "four pictures at most");
    for image in images {
        proxied(&image["image"]["url"], &remote);
    }
    assert_eq!(images[0]["alt"], "写真1", "plain, without the direction override");
    assert_eq!((&images[0]["image"]["width"], &images[0]["image"]["height"]), (&json!(1200), &json!(800)));
    // The video and the fifth picture stay a link.
    assert_eq!(post["remote"]["hasMedia"], true);
}

#[tokio::test]
async fn an_account_elsewhere_is_reported_and_taken_down() {
    let ctx = start().await;
    let remote = Remote::start().await;
    let yui = ctx.federating("yui").await;
    ctx.follow_accepted(&yui, &remote, "mallory").await;
    ctx.send(remote.signed("mallory", "/ap/inbox", &remote.follow("mallory", &ctx.actor_url(&yui).await))).await;
    ctx.send(remote.signed(
        "mallory",
        "/ap/inbox",
        &remote.activity("mallory", "Create", &remote.note("mallory", "<p>x</p>")),
    ))
    .await;
    assert_eq!(ctx.timeline(&yui).await.len(), 1);
    let found =
        ctx.rpc("LookUpRemoteAccount", Some(&yui), json!({ "address": remote.actor("mallory") })).await.unwrap();
    let id = found["account"]["id"].as_str().unwrap().to_owned();

    // A subject anyone signed in can report (owned by nobody here); not anonymously.
    let subjects = &ctx.app.core.subjects;
    let info = subjects.resolve_for_report(SubjectType::SUBJECT_TYPE_REMOTE_ACCOUNT, &id, Some(yui.id)).await.unwrap();
    assert!(info.owner_id.is_nil());
    assert_eq!(info.path, format!("/fediverse/@mallory@{}", remote.host()));
    assert!(info.title.contains("mallory"));
    assert!(subjects.resolve(SubjectType::SUBJECT_TYPE_REMOTE_ACCOUNT, &id, None).await.is_err());

    // A moderator removes it: suspended here, cut off.
    let removed = Event {
        id: Uuid::now_v7(),
        topic: "admin.content.removed".into(),
        actor_id: None,
        occurred_at: chrono::Utc::now(),
        data: json!({ "subject_type": SubjectType::SUBJECT_TYPE_REMOTE_ACCOUNT as i32, "subject_id": id, "reason": "spam" }),
    };
    ctx.fed.on_moderation_event(&removed).await.unwrap();
    ctx.fed.on_moderation_event(&removed).await.unwrap();
    assert!(ctx.timeline(&yui).await.is_empty());
    assert!(ctx.rpc("ListRemoteFollowing", Some(&yui), json!({})).await.unwrap()["accounts"].is_null());
    assert_eq!(ctx.follower_count(&yui).await, 0);
    let create = remote.activity("mallory", "Create", &remote.note("mallory", "<p>y</p>"));
    assert_eq!(ctx.send(remote.signed("mallory", "/ap/inbox", &create)).await.status, 202);
    assert!(ctx.timeline(&yui).await.is_empty());
    assert_eq!(
        ctx.rpc("LookUpRemoteAccount", Some(&yui), json!({ "address": remote.actor("mallory") })).await.unwrap_err(),
        "REMOTE_ACCOUNT_NOT_FOUND"
    );
    assert!(subjects.resolve_for_report(SubjectType::SUBJECT_TYPE_REMOTE_ACCOUNT, &id, Some(yui.id)).await.is_err());
    // Another subject type is another domain's.
    let other = Event {
        data: json!({ "subject_type": SubjectType::SUBJECT_TYPE_NOTE as i32, "subject_id": Uuid::now_v7() }),
        ..removed
    };
    ctx.fed.on_moderation_event(&other).await.unwrap();
    // Others of the same server are not touched.
    ctx.follow_accepted(&yui, &remote, "bob").await;

    // A week later the janitor keeps it: its row is the suspension.
    let db = &ctx.app.core.db;
    sqlx::query("UPDATE federation_remote_actors SET fetched_at = now() - interval '8 days' WHERE uri = $1")
        .bind(remote.actor("mallory"))
        .execute(db)
        .await
        .unwrap();
    // An ordinary account nobody needs, as stale, is not kept.
    sqlx::query(
        "INSERT INTO federation_remote_actors (uri, host, inbox, key_id, public_key_pem, fetched_at)
         VALUES ('https://idle.example/users/z', 'idle.example', 'https://idle.example/inbox', 'https://idle.example/users/z#key', '', now() - interval '8 days')",
    )
    .execute(db)
    .await
    .unwrap();
    ctx.fed.purge().await.unwrap();
    let kept: Vec<String> = sqlx::query_scalar(
        "SELECT uri FROM federation_remote_actors WHERE uri IN ($1, 'https://idle.example/users/z') AND (uri <> $1 OR suspended_at IS NOT NULL)",
    )
    .bind(remote.actor("mallory"))
    .fetch_all(db)
    .await
    .unwrap();
    assert_eq!(kept, [remote.actor("mallory")], "the suspended account stays suspended, the idle one goes");
    let again = remote.activity("mallory", "Create", &remote.note("mallory", "<p>z</p>"));
    assert_eq!(ctx.send(remote.signed("mallory", "/ap/inbox", &again)).await.status, 202);
    assert!(ctx.timeline(&yui).await.is_empty(), "still dropped");
}

#[tokio::test]
async fn nodeinfo_says_what_federation_shows_anyway() {
    let ctx = start().await;
    ctx.federating("yui").await;
    let discovery = ctx.get("/.well-known/nodeinfo").await;
    assert_eq!(discovery.status, 200);
    let link = &discovery.body["links"][0];
    assert_eq!(link["rel"], "http://nodeinfo.diaspora.software/ns/schema/2.1");
    assert_eq!(link["href"], format!("{HERE}/nodeinfo/2.1"));

    let document = ctx.get("/nodeinfo/2.1").await;
    assert_eq!(document.status, 200);
    assert!(document.headers["content-type"].to_str().unwrap().contains("schema/2.1"));
    // What the NodeInfo library reads back.
    let info: actpub_nodeinfo::NodeInfo = serde_json::from_value(document.body.clone()).unwrap();
    assert_eq!(info.software.name, "tokuly");
    assert_eq!(document.body["protocols"], json!(["activitypub"]));
    assert!(document.body["usage"]["users"]["total"].as_u64().unwrap() >= 1);
    assert!(document.body["usage"]["users"].get("activeMonth").is_none(), "no activity figures");

    let off = start_with(tokuly_federation::FederationConfig { enabled: false, ..config() }).await;
    assert_eq!(off.get("/.well-known/nodeinfo").await.status, 404);
    assert_eq!(off.get("/nodeinfo/2.1").await.status, 404);
}

#[tokio::test]
async fn profiles_elsewhere_show_their_header_fields_and_emoji() {
    let ctx = start().await;
    let remote = Remote::start().await;
    let yui = ctx.federating("yui").await;
    remote.rename("eve", json!("eve"), json!("eve :wave:"));
    let found = ctx.rpc("LookUpRemoteAccount", Some(&yui), json!({ "address": remote.actor("eve") })).await.unwrap();
    let account = &found["account"];
    assert_eq!(account["displayName"], "eve :wave:", "codes stay in the name; clients draw them");
    proxied(&account["header"]["url"], &remote);
    // Named fields only, plain: the link's text, never its markup.
    assert_eq!(account["fields"], json!([{ "name": "好きなもの", "value": "猫 :wave:" }]));
    // Only emoji with a shortcode an address can hold, their pictures proxied.
    let emojis = account["emojis"].as_array().unwrap();
    assert_eq!(emojis.len(), 1);
    assert_eq!(emojis[0]["name"], "wave");
    proxied(&emojis[0]["image"]["url"], &remote);

    // A post's own emoji are drawn in its text; its author's name keeps theirs.
    ctx.follow_accepted(&yui, &remote, "eve").await;
    let mut note = remote.note("eve", "<p>こんにちは:blobcat:! 12:30 :wave:</p>");
    note["tag"] = json!([
        { "type": "Emoji", "name": ":blobcat:", "icon": { "type": "Image", "url": format!("http://{}/emoji/blobcat.png", remote.host()) } }
    ]);
    ctx.send(remote.signed("eve", "/ap/inbox", &remote.activity("eve", "Create", &note))).await;
    let post = &ctx.timeline(&yui).await[0];
    let inlines = &post["body"]["blocks"][0]["paragraph"]["inlines"];
    assert_eq!(inlines[0]["text"], "こんにちは");
    assert_eq!(inlines[1]["emoji"]["name"], "blobcat");
    proxied(&inlines[1]["emoji"]["image"]["url"], &remote);
    assert_eq!(inlines[2]["text"], "! 12:30 :wave:", "the post's tag has no :wave:");
    assert_eq!(post["text"], "こんにちは:blobcat:! 12:30 :wave:");
    let author_emojis = post["remote"]["authorEmojis"].as_array().unwrap();
    assert_eq!(author_emojis[0]["name"], "wave");
    proxied(&author_emojis[0]["image"]["url"], &remote);
}
