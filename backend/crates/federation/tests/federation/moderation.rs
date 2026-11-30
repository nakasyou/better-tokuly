//! What accounts elsewhere do to our notes (likes, boosts, replies,
//! mentions), and what staff and people decide about other servers.
use serde_json::{Value, json};
use tokuly_federation::{FederationConfig, instances::Policy};
use tokuly_testkit::TestUser;
use uuid::Uuid;

use crate::common::*;

/// The kinds of the notifications `user` was sent, oldest first.
async fn notices(ctx: &Ctx, user: &TestUser) -> Vec<(String, Value)> {
    ctx.app
        .events("notify.requested")
        .await
        .into_iter()
        .filter(|event| event.data["user_id"] == json!(user.id))
        .map(|event| (event.data["kind"].as_str().unwrap_or_default().to_owned(), event.data))
        .collect()
}

/// How many posts from other servers `user`'s following timeline holds.
async fn remote_posts(ctx: &Ctx, user: &TestUser) -> usize {
    ctx.timeline(user).await.iter().filter(|note| !note["remote"].is_null()).count()
}

/// The counters of a note as its author sees it.
async fn counters(ctx: &Ctx, user: &TestUser, note: Uuid) -> (i64, i64, i64) {
    let note = ctx.notes("GetNote", user, json!({ "noteId": note })).await;
    let count = |name: &str| note["note"]["counters"][name].as_str().map_or(0, |n| n.parse().unwrap());
    (count("likeCount"), count("renoteCount"), count("replyCount"))
}

/// A public note of `user`'s, published to other servers.
async fn published(ctx: &Ctx, user: &TestUser, text: &str) -> (Uuid, String) {
    let note = ctx.post(user, text, "VISIBILITY_PUBLIC").await;
    ctx.fed.note_posted(note, user.id).await.unwrap();
    (note, format!("{HERE}/ap/notes/{note}"))
}

fn like(remote: &Remote, name: &str, kind: &str, object: &str) -> Value {
    json!({
        "@context": "https://www.w3.org/ns/activitystreams",
        "id": format!("{}/{}/{}", remote.actor(name), kind.to_lowercase(), Uuid::now_v7()),
        "type": kind,
        "actor": remote.actor(name),
        "object": object,
    })
}

/// A public reply of `name`'s to `parent`, mentioning `mentions`.
fn reply(remote: &Remote, name: &str, text: &str, parent: Option<&str>, mentions: &[String]) -> Value {
    let mut note = remote.note(name, &format!("<p>{text}</p>"));
    if let Some(parent) = parent {
        note["inReplyTo"] = json!(parent);
    }
    note["tag"] = json!(mentions.iter().map(|href| json!({ "type": "Mention", "href": href })).collect::<Vec<_>>());
    note
}

#[tokio::test]
async fn likes_boosts_replies_and_mentions_reach_our_notes() {
    let ctx = start().await;
    let remote = Remote::start().await;
    let yui = ctx.federating("yui").await;
    let (note, note_url) = published(&ctx, &yui, "こんにちは").await;
    let send = |name: &'static str, activity: Value| {
        let request = remote.signed(name, "/ap/inbox", &activity);
        let ctx = &ctx;
        async move { ctx.send(request).await.status }
    };

    let liked = like(&remote, "bob", "Like", &note_url);
    assert_eq!(send("bob", liked.clone()).await, 202);
    // Again, and under another ID: still one like of bob's.
    send("bob", liked.clone()).await;
    send("bob", like(&remote, "bob", "Like", &note_url)).await;
    send("bob", like(&remote, "bob", "Announce", &note_url)).await;
    assert_eq!(counters(&ctx, &yui, note).await, (1, 1, 0));

    let answer = reply(&remote, "carol", "すてき!", Some(&note_url), &[]);
    send("carol", remote.activity("carol", "Create", &answer)).await;
    assert_eq!(counters(&ctx, &yui, note).await, (1, 1, 1));
    let mention = reply(&remote, "dave", "ねえ見て", None, &[ctx.actor_url(&yui).await]);
    send("dave", remote.activity("dave", "Create", &mention)).await;

    let kinds: Vec<String> = notices(&ctx, &yui).await.into_iter().map(|(kind, _)| kind).collect();
    assert_eq!(kinds, ["note.remote_like", "note.remote_boost", "note.remote_reply", "note.remote_mention"]);
    let (_, reply_notice) = &notices(&ctx, &yui).await[2];
    assert_eq!(reply_notice["body"]["ja"], "すてき!");
    // A reply opens who wrote it (to block them, or hide their server); a like the note.
    assert_eq!(reply_notice["path"], format!("/fediverse/@carol@{}", remote.host()));
    assert_eq!(notices(&ctx, &yui).await[0].1["path"], format!("/notes/{note}"));

    // Undo and Delete take them back; someone else's Undo does nothing.
    send("carol", remote.activity("carol", "Undo", &liked)).await;
    assert_eq!(counters(&ctx, &yui, note).await, (1, 1, 1));
    send("bob", remote.activity("bob", "Undo", &liked)).await;
    send("carol", remote.activity("carol", "Delete", &json!({ "id": answer["id"], "type": "Tombstone" }))).await;
    assert_eq!(counters(&ctx, &yui, note).await, (0, 1, 0));

    // Not a note of ours, or not one published: nothing.
    send("bob", like(&remote, "bob", "Like", &format!("{HERE}/ap/notes/{}", Uuid::now_v7()))).await;
    let friends_only = ctx.post(&yui, "内緒", "VISIBILITY_FRIENDS").await;
    send("bob", like(&remote, "bob", "Like", &format!("{HERE}/ap/notes/{friends_only}"))).await;
    assert_eq!(notices(&ctx, &yui).await.len(), 4);
}

#[tokio::test]
async fn a_post_made_private_afterwards_stops_counting_and_showing() {
    let ctx = start().await;
    let remote = Remote::start().await;
    let yui = ctx.federating("yui").await;
    let (note, note_url) = published(&ctx, &yui, "どう思う?").await;
    let send = |name: &'static str, kind: &'static str, object: Value| {
        let request = remote.signed(name, "/ap/inbox", &remote.activity(name, kind, &object));
        let ctx = &ctx;
        async move { ctx.send(request).await.status }
    };
    let narrowed = |mut object: Value, name: &str| {
        object["to"] = json!([format!("{}/followers", remote.actor(name))]);
        object["cc"] = json!([]);
        object
    };
    // A public reply counts; made followers-only, it does not any more.
    let answer = reply(&remote, "carol", "いいと思う", Some(&note_url), &[]);
    send("carol", "Create", answer.clone()).await;
    assert_eq!(counters(&ctx, &yui, note).await, (0, 0, 1));
    assert_eq!(send("carol", "Update", narrowed(answer, "carol")).await, 202);
    assert_eq!(counters(&ctx, &yui, note).await, (0, 0, 0));
    // A followed account's public post leaves the timeline the same way.
    ctx.follow_accepted(&yui, &remote, "bob").await;
    let post = remote.note("bob", "<p>みんなへ</p>");
    send("bob", "Create", post.clone()).await;
    assert_eq!(remote_posts(&ctx, &yui).await, 1);
    send("bob", "Update", narrowed(post, "bob")).await;
    assert_eq!(remote_posts(&ctx, &yui).await, 0);
}

#[tokio::test]
async fn blocks_minors_hidden_servers_and_muted_words_hold() {
    let ctx = start().await;
    let remote = Remote::start().await;
    let yui = ctx.federating("yui").await;
    let (note, note_url) = published(&ctx, &yui, "こんにちは").await;
    let send = |name: &'static str, activity: Value| {
        let request = remote.signed(name, "/ap/inbox", &activity);
        let ctx = &ctx;
        async move { ctx.send(request).await.status }
    };

    // Blocked: nothing at all.
    ctx.rpc("BlockRemoteAccount", Some(&yui), json!({ "actorUrl": remote.actor("mallory") })).await.unwrap();
    send("mallory", like(&remote, "mallory", "Like", &note_url)).await;
    assert_eq!(counters(&ctx, &yui, note).await, (0, 0, 0));

    // A muted word: counted, not announced.
    ctx.notes_mute(&yui, "ネタバレ").await;
    send("carol", remote.activity("carol", "Create", &reply(&remote, "carol", "ネタバレだけど", Some(&note_url), &[])))
        .await;
    assert_eq!(counters(&ctx, &yui, note).await, (0, 0, 1));
    assert!(notices(&ctx, &yui).await.is_empty());

    // A hidden server: counted, not announced.
    ctx.rpc("HideRemoteServer", Some(&yui), json!({ "host": remote.host() })).await.unwrap();
    send("bob", like(&remote, "bob", "Like", &note_url)).await;
    assert_eq!(counters(&ctx, &yui, note).await, (1, 0, 1));
    assert!(notices(&ctx, &yui).await.is_empty());
    let listed = ctx.rpc("ListHiddenRemoteServers", Some(&yui), json!({})).await.unwrap();
    assert_eq!(listed["hosts"], json!([remote.host()]));
    ctx.rpc("UnhideRemoteServer", Some(&yui), json!({ "host": remote.host() })).await.unwrap();

    // Turned 17 by an admin's fix: no longer federates, hears of nothing.
    sqlx::query("UPDATE users SET birthdate = $2 WHERE id = $1")
        .bind(yui.id)
        .bind(chrono::Utc::now().date_naive() - chrono::Duration::days(17 * 365))
        .execute(&ctx.app.core.db)
        .await
        .unwrap();
    send("dave", like(&remote, "dave", "Like", &note_url)).await;
    assert_eq!(counters(&ctx, &yui, note).await, (1, 0, 1));
    assert!(notices(&ctx, &yui).await.is_empty());
}

#[tokio::test]
async fn interactions_count_towards_the_accounts_cap() {
    let ctx = start_with(FederationConfig { posts_per_actor_per_minute: 2, ..config() }).await;
    let remote = Remote::start().await;
    let yui = ctx.federating("yui").await;
    let name = format!("fan{}", Uuid::now_v7().simple());
    let mut liked = Vec::new();
    for i in 0..3 {
        let (note, url) = published(&ctx, &yui, &format!("note {i}")).await;
        ctx.send(remote.signed(&name, "/ap/inbox", &like(&remote, &name, "Like", &url))).await;
        liked.push(counters(&ctx, &yui, note).await.0);
    }
    assert_eq!(liked, [1, 1, 0]);
}

#[tokio::test]
async fn hiding_a_server_takes_its_posts_out_of_ones_timeline() {
    let ctx = start().await;
    let remote = Remote::start().await;
    let yui = ctx.federating("yui").await;
    ctx.follow_accepted(&yui, &remote, "bob").await;
    ctx.send(remote.signed("bob", "/ap/inbox", &remote.activity("bob", "Create", &remote.note("bob", "<p>x</p>"))))
        .await;
    assert_eq!(ctx.timeline(&yui).await.len(), 1);

    ctx.rpc("HideRemoteServer", Some(&yui), json!({ "host": remote.host() })).await.unwrap();
    assert!(ctx.timeline(&yui).await.is_empty());
    let found = ctx.rpc("LookUpRemoteAccount", Some(&yui), json!({ "address": remote.actor("bob") })).await.unwrap();
    assert_eq!(found["account"]["serverHidden"], true);
    assert_eq!(found["account"]["followState"], "REMOTE_FOLLOW_STATE_FOLLOWING", "still followed");
    // While hidden, new posts are not taken for yui; shown again, the next ones are.
    ctx.send(remote.signed("bob", "/ap/inbox", &remote.activity("bob", "Create", &remote.note("bob", "<p>y</p>"))))
        .await;
    ctx.rpc("UnhideRemoteServer", Some(&yui), json!({ "host": remote.host() })).await.unwrap();
    assert!(ctx.timeline(&yui).await.is_empty(), "what was there went with the hiding");
    ctx.send(remote.signed("bob", "/ap/inbox", &remote.activity("bob", "Create", &remote.note("bob", "<p>z</p>"))))
        .await;
    assert_eq!(ctx.timeline(&yui).await.len(), 1);
    assert_eq!(
        ctx.rpc("HideRemoteServer", Some(&yui), json!({ "host": "not a host" })).await.unwrap_err(),
        "INVALID_HOST"
    );
}

#[tokio::test]
async fn staff_silence_limit_and_suspend_servers() {
    let ctx = start().await;
    let remote = Remote::start().await;
    let host = remote.host();
    let moderator = ctx.app.user_with_roles("mod", &["moderator"]).await;
    let yui = ctx.federating("yui").await;
    let other = ctx.federating("other").await;
    let (note, note_url) = published(&ctx, &yui, "こんにちは").await;

    // Only moderators.
    assert_eq!(ctx.admin("ListInstances", Some(&yui), json!({})).await.unwrap_err(), "FORBIDDEN");
    let policy = |policy: &str, reason: &str| json!({ "host": host, "policy": policy, "reason": reason });
    assert_eq!(
        ctx.admin("SetInstancePolicy", Some(&moderator), policy("INSTANCE_POLICY_SILENCE", " ")).await.unwrap_err(),
        "REASON_REQUIRED"
    );

    // Silenced: only who follows its accounts hears from them.
    ctx.follow_accepted(&yui, &remote, "bob").await;
    ctx.admin("SetInstancePolicy", Some(&moderator), policy("INSTANCE_POLICY_SILENCE", "スパムが多い")).await.unwrap();
    ctx.send(remote.signed("bob", "/ap/inbox", &like(&remote, "bob", "Like", &note_url))).await;
    ctx.send(remote.signed("carol", "/ap/inbox", &like(&remote, "carol", "Like", &note_url))).await;
    let kinds: Vec<_> = notices(&ctx, &yui).await.into_iter().map(|(kind, _)| kind).collect();
    assert_eq!(kinds, ["note.remote_like"], "bob's, whom yui follows; carol's is counted only");
    assert_eq!(counters(&ctx, &yui, note).await.0, 2);

    // Limited: no new follows either way.
    ctx.admin("SetInstancePolicy", Some(&moderator), policy("INSTANCE_POLICY_LIMIT", "様子見")).await.unwrap();
    assert_eq!(
        ctx.rpc("FollowRemoteAccount", Some(&other), json!({ "actorUrl": remote.actor("dave") })).await.unwrap_err(),
        "REMOTE_SERVER_LIMITED"
    );
    ctx.send(remote.signed("dave", "/ap/inbox", &remote.follow("dave", &ctx.actor_url(&other).await))).await;
    assert_eq!(ctx.follower_count(&other).await, 0);

    // The list, with its counts.
    let list = ctx.admin("ListInstances", Some(&moderator), json!({ "query": host })).await.unwrap();
    let instance = &list["instances"][0];
    assert_eq!(instance["host"], host);
    assert_eq!(instance["policy"], "INSTANCE_POLICY_LIMIT");
    assert_eq!(instance["followingCount"], "1");
    assert_eq!(instance["interactionCount"], "2");

    // Suspended: everything of it goes, nothing more is taken or sent.
    ctx.send(remote.signed("bob", "/ap/inbox", &remote.activity("bob", "Create", &remote.note("bob", "<p>x</p>"))))
        .await;
    assert_eq!(remote_posts(&ctx, &yui).await, 1);
    ctx.admin("SetInstancePolicy", Some(&moderator), policy("INSTANCE_POLICY_SUSPEND", "違法な内容")).await.unwrap();
    assert_eq!(remote_posts(&ctx, &yui).await, 0);
    assert!(ctx.rpc("ListRemoteFollowing", Some(&yui), json!({})).await.unwrap()["accounts"].is_null());
    assert_eq!(counters(&ctx, &yui, note).await, (0, 0, 0));
    assert_eq!(
        ctx.send(remote.signed("erin", "/ap/inbox", &like(&remote, "erin", "Like", &note_url))).await.status,
        202
    );
    assert_eq!(counters(&ctx, &yui, note).await, (0, 0, 0));
    assert_eq!(
        ctx.rpc("LookUpRemoteAccount", Some(&yui), json!({ "address": format!("@bob@{host}") })).await.unwrap_err(),
        "REMOTE_ACCOUNT_NOT_FOUND"
    );
    // A note published now goes nowhere near it (nobody there follows yui anyway): nothing pending for it.
    let before = remote.received().len();
    ctx.deliver_all(&yui).await;
    assert_eq!(remote.received().len(), before);

    // The decisions, newest first, with who and why.
    let actions = ctx.admin("ListInstanceActions", Some(&moderator), json!({ "host": host })).await.unwrap();
    let actions = actions["actions"].as_array().unwrap();
    assert_eq!(actions.len(), 3);
    assert_eq!(actions[0]["policyAfter"], "INSTANCE_POLICY_SUSPEND");
    assert_eq!(actions[0]["policyBefore"], "INSTANCE_POLICY_LIMIT");
    assert_eq!(actions[0]["reason"], "違法な内容");
    assert_eq!(actions[0]["staff"]["id"], moderator.id.to_string());
}

#[tokio::test]
async fn a_suspended_server_cannot_come_back_under_another_name_of_its() {
    let ctx = start().await;
    let moderator = ctx.app.user_with_roles("mod", &["moderator"]).await;
    let yui = ctx.federating("yui").await;
    let db = &ctx.app.core.db;
    // Accounts of it under a subdomain and with a trailing dot, one of them followed.
    for (uri, host) in
        [("https://a.evil.example/users/x", "a.evil.example"), ("https://evil.example./users/y", "evil.example.")]
    {
        sqlx::query(
            "INSERT INTO federation_remote_actors (uri, host, inbox, key_id, public_key_pem)
             VALUES ($1, $2, $1 || '/inbox', $1 || '#key', '')",
        )
        .bind(uri)
        .bind(host)
        .execute(db)
        .await
        .unwrap();
    }
    sqlx::query(
        "INSERT INTO federation_following (user_id, actor_uri, follow_id, state) VALUES ($1, $2, $3, 'accepted')",
    )
    .bind(yui.id)
    .bind("https://a.evil.example/users/x")
    .bind(format!("{HERE}/follows/{}", Uuid::now_v7()))
    .execute(db)
    .await
    .unwrap();

    let suspend = json!({ "host": "Evil.Example.", "policy": "INSTANCE_POLICY_SUSPEND", "reason": "違法な内容" });
    ctx.admin("SetInstancePolicy", Some(&moderator), suspend).await.unwrap();
    for host in ["evil.example", "a.evil.example", "b.a.evil.example", "evil.example.", "a.evil.example."] {
        assert_eq!(ctx.fed.policy_of(host).await.unwrap(), Policy::Suspend, "{host}");
    }
    assert_eq!(ctx.fed.policy_of("notevil.example").await.unwrap(), Policy::None);
    let follows: i64 = sqlx::query_scalar("SELECT count(*) FROM federation_following WHERE user_id = $1")
        .bind(yui.id)
        .fetch_one(db)
        .await
        .unwrap();
    assert_eq!(follows, 0, "the subdomain's follows went with the server");
    let listed = ctx.admin("ListInstances", Some(&moderator), json!({ "query": "evil" })).await.unwrap();
    assert_eq!(listed["instances"][0]["host"], "evil.example");
    // What is typed is taken literally: `_` and `%` are not wildcards, nor dropped.
    for query in ["evi_l", "%", "e%"] {
        let listed = ctx.admin("ListInstances", Some(&moderator), json!({ "query": query })).await.unwrap();
        assert_eq!(listed["instances"].as_array().map_or(0, Vec::len), 0, "{query}");
    }
}

#[tokio::test]
async fn a_like_is_named_on_its_own_server() {
    let ctx = start().await;
    let remote = Remote::start().await;
    let yui = ctx.federating("yui").await;
    let (note, note_url) = published(&ctx, &yui, "こんにちは").await;
    // Mallory takes the ID bob's server would give bob's like: refused, so bob's still counts.
    let bobs = like(&remote, "bob", "Like", &note_url);
    let squatted = {
        let mut activity = like(&remote, "mallory", "Like", &note_url);
        activity["id"] = json!("https://elsewhere.example/likes/1");
        activity
    };
    assert_eq!(ctx.send(remote.signed("mallory", "/ap/inbox", &squatted)).await.status, 400);
    assert_eq!(ctx.send(remote.signed("bob", "/ap/inbox", &bobs)).await.status, 202);
    assert_eq!(counters(&ctx, &yui, note).await, (1, 0, 0));
}

/// An account of `host` as if fetched just now (no request leaves), followed
/// by `user` and read in their timeline.
async fn known_and_read(ctx: &Ctx, user: &TestUser, host: &str, name: &str) -> String {
    let uri = format!("https://{host}/users/{name}");
    sqlx::query(
        "INSERT INTO federation_remote_actors (uri, host, inbox, key_id, public_key_pem, username, fetched_at)
         VALUES ($1, $2, $1 || '/inbox', $1 || '#key', '', $3, now())",
    )
    .bind(&uri)
    .bind(host)
    .bind(name)
    .execute(&ctx.app.core.db)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO federation_following (user_id, actor_uri, follow_id, state) VALUES ($1, $2, $3, 'accepted')",
    )
    .bind(user.id)
    .bind(&uri)
    .bind(format!("{HERE}/follows/{}", Uuid::now_v7()))
    .execute(&ctx.app.core.db)
    .await
    .unwrap();
    let mut tx = ctx.app.core.db.begin().await.unwrap();
    let author = tokuly_notes::remote::RemoteAuthor {
        actor_uri: uri.clone(),
        address: format!("@{name}@{host}"),
        display_name: name.into(),
        profile_url: String::new(),
        avatar_url: String::new(),
        emojis: Vec::new(),
    };
    tokuly_notes::remote::add_reader(&mut tx, user.id, &author).await.unwrap();
    tx.commit().await.unwrap();
    uri
}

async fn reads(ctx: &Ctx, user: &TestUser, uri: &str) -> bool {
    sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM note_remote_readers r JOIN note_remote_authors a ON a.id = r.author_id
                        WHERE r.user_id = $1 AND a.actor_uri = $2)",
    )
    .bind(user.id)
    .bind(uri)
    .fetch_one(&ctx.app.core.db)
    .await
    .unwrap()
}

#[tokio::test]
async fn hiding_a_server_hides_its_subdomains_and_no_more() {
    let ctx = start().await;
    let yui = ctx.federating("yui").await;
    let sub = known_and_read(&ctx, &yui, "a.shady.example", "x").await;
    let sibling = known_and_read(&ctx, &yui, "notshady.example", "y").await;
    let hidden = |uri: String| {
        let (ctx, yui) = (&ctx, &yui);
        async move {
            let found = ctx.rpc("LookUpRemoteAccount", Some(yui), json!({ "address": uri })).await.unwrap();
            found["account"]["serverHidden"] == true
        }
    };
    ctx.rpc("HideRemoteServer", Some(&yui), json!({ "host": "shady.example" })).await.unwrap();
    assert!(!reads(&ctx, &yui, &sub).await, "the subdomain's account left the timeline");
    assert!(hidden(sub.clone()).await);
    assert!(reads(&ctx, &yui, &sibling).await && !hidden(sibling.clone()).await, "another domain is not touched");
    // Showing the subdomain lifts the hiding of the domain it is under.
    ctx.rpc("UnhideRemoteServer", Some(&yui), json!({ "host": "a.shady.example" })).await.unwrap();
    assert!(reads(&ctx, &yui, &sub).await && !hidden(sub.clone()).await);
}

#[tokio::test]
async fn an_icann_suffix_is_no_server() {
    let ctx = start().await;
    let moderator = ctx.app.user_with_roles("mod", &["moderator"]).await;
    let yui = ctx.federating("yui").await;
    for host in ["co.jp", "co.uk"] {
        let policy = json!({ "host": host, "policy": "INSTANCE_POLICY_SUSPEND", "reason": "全部" });
        assert_eq!(ctx.admin("SetInstancePolicy", Some(&moderator), policy).await.unwrap_err(), "PUBLIC_SUFFIX");
        assert_eq!(
            ctx.rpc("HideRemoteServer", Some(&yui), json!({ "host": host })).await.unwrap_err(),
            "PUBLIC_SUFFIX"
        );
    }
    // A server under one holds for itself and its subdomains, not its neighbours.
    let policy = json!({ "host": "b.co.jp", "policy": "INSTANCE_POLICY_SUSPEND", "reason": "違法な内容" });
    ctx.admin("SetInstancePolicy", Some(&moderator), policy).await.unwrap();
    assert_eq!(ctx.fed.policy_of("m.b.co.jp").await.unwrap(), Policy::Suspend);
    assert_eq!(ctx.fed.policy_of("c.co.jp").await.unwrap(), Policy::None);
}

#[tokio::test]
async fn a_service_that_hands_out_names_is_decided_about_as_a_whole_or_per_name() {
    let ctx = start().await;
    let moderator = ctx.app.user_with_roles("mod", &["moderator"]).await;
    let suspend = |host: &str| json!({ "host": host, "policy": "INSTANCE_POLICY_SUSPEND", "reason": "スパム" });
    // The whole service (a private entry of the list): every name it hands out.
    ctx.admin("SetInstancePolicy", Some(&moderator), suspend("ngrok-free.app")).await.unwrap();
    for host in ["x1.ngrok-free.app", "x2.ngrok-free.app", "a.x3.ngrok-free.app"] {
        assert_eq!(ctx.fed.policy_of(host).await.unwrap(), Policy::Suspend, "{host}");
    }
    // One name it handed out: that one only, never a neighbour.
    ctx.admin("SetInstancePolicy", Some(&moderator), suspend("alice.github.io")).await.unwrap();
    assert_eq!(ctx.fed.policy_of("alice.github.io").await.unwrap(), Policy::Suspend);
    assert_eq!(ctx.fed.policy_of("m.alice.github.io").await.unwrap(), Policy::Suspend);
    assert_eq!(ctx.fed.policy_of("bob.github.io").await.unwrap(), Policy::None);
    // A person may hide a whole service too.
    let yui = ctx.federating("yui").await;
    ctx.rpc("HideRemoteServer", Some(&yui), json!({ "host": "github.io" })).await.unwrap();
}

#[tokio::test]
async fn a_suspension_of_a_service_decided_before_keeps_holding() {
    let ctx = start().await;
    // As stored by an earlier version, before private entries were told apart.
    sqlx::query("INSERT INTO federation_instances (host, policy, reason) VALUES ('fly.dev', 'suspend', 'スパム')")
        .execute(&ctx.app.core.db)
        .await
        .unwrap();
    assert_eq!(ctx.fed.policy_of("spam1.fly.dev").await.unwrap(), Policy::Suspend);
    assert_eq!(ctx.fed.policy_of("fly.dev").await.unwrap(), Policy::Suspend);
}

#[tokio::test]
async fn a_reply_behind_a_content_warning_is_quoted_by_its_warning() {
    let ctx = start().await;
    let remote = Remote::start().await;
    let yui = ctx.federating("yui").await;
    let (_, note_url) = published(&ctx, &yui, "映画みた!").await;
    let send = |name: &'static str, object: Value| {
        let request = remote.signed(name, "/ap/inbox", &remote.activity(name, "Create", &object));
        let ctx = &ctx;
        async move { ctx.send(request).await.status }
    };
    let mut spoiler = reply(&remote, "carol", "犯人は執事", Some(&note_url), &[]);
    spoiler["summary"] = json!("ネタバレ");
    assert_eq!(send("carol", spoiler).await, 202);
    // `sensitive` without a line, and a mention behind a warning.
    let mut sensitive = reply(&remote, "dave", "見ないで", Some(&note_url), &[]);
    sensitive["sensitive"] = json!(true);
    send("dave", sensitive).await;
    let mut mention = reply(&remote, "erin", "結末は", None, &[ctx.actor_url(&yui).await]);
    mention["summary"] = json!("<p>ネタバレ注意</p>");
    send("erin", mention).await;

    let bodies: Vec<(String, Value)> =
        notices(&ctx, &yui).await.into_iter().map(|(kind, notice)| (kind, notice["body"].clone())).collect();
    assert_eq!(bodies.len(), 3);
    assert_eq!(bodies[0].1["ja"], "⚠️ ネタバレ");
    assert_eq!(bodies[1].1["ja"], "注意書きのついた投稿");
    assert_eq!(bodies[1].1["en"], "A post with a content warning");
    assert_eq!((bodies[2].0.as_str(), &bodies[2].1["ja"]), ("note.remote_mention", &json!("⚠️ ネタバレ注意")));
    for (_, body) in &bodies {
        for hidden in ["犯人", "見ないで", "結末"] {
            assert!(!body.to_string().contains(hidden), "{body} quotes what the warning covers");
        }
    }
}

#[tokio::test]
async fn a_reply_or_mention_deleted_or_narrowed_elsewhere_leaves_the_inbox() {
    let ctx = start().await;
    let remote = Remote::start().await;
    let (yui, mio) = (ctx.federating("yui").await, ctx.federating("mio").await);
    let (_, note_url) = published(&ctx, &yui, "映画みた!").await;
    let send = |name: &'static str, kind: &'static str, object: Value| {
        let request = remote.signed(name, "/ap/inbox", &remote.activity(name, kind, &object));
        let ctx = &ctx;
        async move { ctx.send(request).await.status }
    };
    let deleted = reply(&remote, "carol", "犯人は執事", Some(&note_url), &[]);
    let narrowed = reply(&remote, "dave", "犯人は庭師", Some(&note_url), &[]);
    let mention = reply(&remote, "erin", "犯人はメイド", None, &[ctx.actor_url(&mio).await]);
    for (name, post) in [("carol", &deleted), ("dave", &narrowed), ("erin", &mention)] {
        assert_eq!(send(name, "Create", post.clone()).await, 202);
    }
    send("bob", "Like", json!(note_url)).await;
    assert_eq!(ctx.inbox(&yui).await.len(), 3);
    assert_eq!(ctx.inbox(&mio).await.len(), 1);

    // Deleted there (twice: at least once), narrowed to followers there.
    for _ in 0..2 {
        send("carol", "Delete", json!({ "id": deleted["id"], "type": "Tombstone" })).await;
    }
    let mut followers_only = narrowed.clone();
    followers_only["to"] = json!([format!("{}/followers", remote.actor("dave"))]);
    followers_only["cc"] = json!([]);
    assert_eq!(send("dave", "Update", followers_only).await, 202);
    send("erin", "Delete", json!({ "id": mention["id"], "type": "Tombstone" })).await;

    // The excerpts are gone; bob's like of the note stays.
    let left = ctx.inbox(&yui).await;
    assert_eq!(left.iter().map(|(kind, _)| kind.as_str()).collect::<Vec<_>>(), ["note.remote_like"]);
    assert!(ctx.inbox(&mio).await.is_empty());
    let withdrawn = ctx.app.events("federation.interaction.withdrawn").await;
    let ours = withdrawn.iter().filter(|event| [json!(yui.id), json!(mio.id)].contains(&event.data["user_id"]));
    assert_eq!(ours.count(), 3, "one per interaction, not per Delete");
}

#[tokio::test]
async fn a_content_warning_added_elsewhere_covers_what_the_notification_quoted() {
    let ctx = start().await;
    let remote = Remote::start().await;
    let (yui, mio) = (ctx.federating("yui").await, ctx.federating("mio").await);
    let (note, note_url) = published(&ctx, &yui, "映画みた!").await;
    let send = |kind: &'static str, object: Value| {
        let request = remote.signed("carol", "/ap/inbox", &remote.activity("carol", kind, &object));
        let ctx = &ctx;
        async move { ctx.send(request).await.status }
    };
    let post = reply(&remote, "carol", "犯人は執事", Some(&note_url), &[ctx.actor_url(&mio).await]);
    send("Create", post.clone()).await;
    assert_eq!(ctx.inbox(&yui).await, [("note.remote_reply".to_owned(), "犯人は執事".to_owned())]);

    // Edited there: a warning over the same text.
    let revision = |summary: Option<&str>, updated: &str| {
        let mut revised = post.clone();
        revised["summary"] = json!(summary);
        revised["updated"] = json!(updated);
        revised
    };
    assert_eq!(send("Update", revision(Some("ネタバレ"), "2026-11-28T11:00:00Z")).await, 202);
    send("Update", revision(Some("ネタバレ"), "2026-11-28T11:00:00Z")).await;
    // An older revision arriving late does not bring the text back.
    send("Update", revision(None, "2026-11-28T10:30:00Z")).await;

    for user in [&yui, &mio] {
        let inbox = ctx.inbox(user).await;
        assert_eq!(inbox.len(), 1, "no second notification");
        assert_eq!(inbox[0].1, "⚠️ ネタバレ");
    }
    assert_eq!(notices(&ctx, &yui).await.len(), 1);
    assert_eq!(counters(&ctx, &yui, note).await, (0, 0, 1), "and no second reply");

    // `sensitive` without a line: the generic words.
    let mut sensitive = revision(None, "2026-11-28T12:00:00Z");
    sensitive["sensitive"] = json!(true);
    send("Update", sensitive).await;
    assert_eq!(ctx.inbox(&yui).await[0].1, "注意書きのついた投稿");
}
