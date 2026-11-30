//! Mini apps: the owner's manifest, staff review and what people grant.
use tokuly_proto::dev::*;
use tokuly_testkit::{RpcError, TestUser};
use uuid::Uuid;

use crate::common::*;

const MINI_APP_SERVICE: &str = "tokuly.dev.v1.MiniAppService";
const REVIEW_SERVICE: &str = "tokuly.dev.v1.MiniAppReviewService";
const LAUNCH_URL: &str = "https://warikan.example/app";

async fn call<Req, Res>(ctx: &Ctx, method: &str, caller: &TestUser, request: &Req) -> Result<Res, RpcError>
where
    Req: serde::Serialize,
    Res: serde::de::DeserializeOwned,
{
    let service =
        if matches!(method, "ListMiniAppReviews" | "ReviewMiniApp") { REVIEW_SERVICE } else { MINI_APP_SERVICE };
    ctx.app.call(&format!("{service}/{method}"), Some(caller), request).await
}

fn manifest(app_id: &str, launch_url: &str, scopes: &[&str]) -> SetMiniAppManifestRequest {
    SetMiniAppManifestRequest {
        app_id: app_id.into(),
        name: "割り勘".into(),
        launch_url: launch_url.into(),
        scopes: scopes.iter().map(|s| s.to_string()).collect(),
        ..Default::default()
    }
}

async fn set(ctx: &Ctx, owner: &TestUser, request: &SetMiniAppManifestRequest) -> MiniAppReview {
    let set: SetMiniAppManifestResponse =
        call(ctx, "SetMiniAppManifest", owner, request).await.expect("manifest is set");
    set.review.into_option().expect("review")
}

async fn submit(ctx: &Ctx, owner: &TestUser, app_id: &str) -> Result<MiniAppReview, RpcError> {
    let request = SubmitMiniAppRequest { app_id: app_id.into(), ..Default::default() };
    call::<_, SubmitMiniAppResponse>(ctx, "SubmitMiniApp", owner, &request)
        .await
        .map(|submitted| submitted.review.into_option().expect("review"))
}

async fn review(
    ctx: &Ctx,
    moderator: &TestUser,
    app_id: &str,
    revision: i32,
    approve: bool,
    note: &str,
) -> Result<MiniAppReview, RpcError> {
    let request =
        ReviewMiniAppRequest { app_id: app_id.into(), revision, approve, note: note.into(), ..Default::default() };
    call::<_, ReviewMiniAppResponse>(ctx, "ReviewMiniApp", moderator, &request)
        .await
        .map(|reviewed| reviewed.review.into_option().expect("review"))
}

async fn open(ctx: &Ctx, person: &TestUser, app_id: &str) -> Result<GetMiniAppResponse, RpcError> {
    call(ctx, "GetMiniApp", person, &GetMiniAppRequest { app_id: app_id.into(), ..Default::default() }).await
}

async fn grant(ctx: &Ctx, person: &TestUser, app_id: &str, scopes: &[&str]) -> Result<GrantMiniAppResponse, RpcError> {
    let request = GrantMiniAppRequest {
        app_id: app_id.into(),
        scopes: scopes.iter().map(|s| s.to_string()).collect(),
        ..Default::default()
    };
    call(ctx, "GrantMiniApp", person, &request).await
}

/// An application of `owner` with an approved mini app asking for `scopes`.
async fn approved(ctx: &Ctx, owner: &TestUser, moderator: &TestUser, scopes: &[&str]) -> String {
    let app = create_app(ctx, owner, &["notes:read"], AppClientType::APP_CLIENT_TYPE_PUBLIC).await;
    let draft = set(ctx, owner, &manifest(&app.id, LAUNCH_URL, scopes)).await;
    submit(ctx, owner, &app.id).await.expect("submitted");
    review(ctx, moderator, &app.id, draft.revision, true, "").await.expect("approved");
    app.id
}

#[tokio::test]
async fn people_open_only_the_approved_copy() {
    let ctx = start().await;
    let (dana, mod_, eve) =
        (ctx.app.user("dana").await, ctx.app.user_with_roles("mod", &["moderator"]).await, ctx.app.user("eve").await);
    let app = create_app(&ctx, &dana, &["notes:read"], AppClientType::APP_CLIENT_TYPE_PUBLIC).await;
    let icon = ctx.images.upload(dana.id);
    let draft = set(
        &ctx,
        &dana,
        &SetMiniAppManifestRequest {
            icon_asset_id: Some(icon.to_string()),
            ..manifest(&app.id, LAUNCH_URL, &["friends", "profile"])
        },
    )
    .await;
    assert_eq!(draft.state.as_known(), Some(MiniAppReviewState::MINI_APP_REVIEW_STATE_DRAFT));
    assert_eq!(draft.draft.as_option().unwrap().scopes, ["profile", "friends"], "catalogue order");
    assert!(draft.live.as_option().is_none());
    assert_eq!(
        open(&ctx, &eve, &app.id).await.unwrap_err().reason,
        "MINI_APP_NOT_FOUND",
        "a draft is nobody's to open"
    );

    let waiting = submit(&ctx, &dana, &app.id).await.unwrap();
    assert_eq!(waiting.state.as_known(), Some(MiniAppReviewState::MINI_APP_REVIEW_STATE_IN_REVIEW));
    // Submitting again while it waits changes nothing.
    assert_eq!(submit(&ctx, &dana, &app.id).await.unwrap().submitted_at, waiting.submitted_at);
    assert_eq!(open(&ctx, &eve, &app.id).await.unwrap_err().reason, "MINI_APP_NOT_FOUND", "nor is one in review");
    let queue: ListMiniAppReviewsResponse =
        call(&ctx, "ListMiniAppReviews", &mod_, &ListMiniAppReviewsRequest::default()).await.unwrap();
    let queued = queue.reviews.iter().find(|r| r.app_id == app.id).expect("in the queue");
    assert_eq!(queued.app.as_option().unwrap().owner.as_option().unwrap().handle, dana.handle);

    let decided = review(&ctx, &mod_, &app.id, queued.revision, true, "").await.unwrap();
    assert_eq!(decided.state.as_known(), Some(MiniAppReviewState::MINI_APP_REVIEW_STATE_APPROVED));
    assert_eq!(ctx.notifications(dana.id, "dev.mini_app_reviewed").await.len(), 1);
    let opened = open(&ctx, &eve, &app.id).await.unwrap();
    let mini_app = opened.mini_app.as_option().unwrap();
    assert_eq!(
        (mini_app.name.as_str(), mini_app.launch_url.as_str(), mini_app.origin.as_str()),
        ("割り勘", LAUNCH_URL, "https://warikan.example")
    );
    assert_eq!(mini_app.scopes.iter().map(|s| s.scope.as_str()).collect::<Vec<_>>(), ["profile", "friends"]);
    assert_eq!(mini_app.developer.as_option().unwrap().id, dana.id.to_string());
    assert!(opened.granted_scopes.is_empty());
    assert_eq!(ctx.images.held_by(&format!("dev:mini-app-live-icon:{}", app.id)), Some(icon));

    // An edit is a new draft; people keep the approved copy until it is approved too.
    let other_icon = ctx.images.upload(dana.id);
    let edit = SetMiniAppManifestRequest {
        icon_asset_id: Some(other_icon.to_string()),
        ..manifest(&app.id, "https://elsewhere.example/", &["profile"])
    };
    let edited = set(&ctx, &dana, &edit).await;
    assert_eq!(
        (edited.state.as_known(), edited.revision),
        (Some(MiniAppReviewState::MINI_APP_REVIEW_STATE_DRAFT), decided.revision + 1)
    );
    assert_eq!(edited.live.as_option().unwrap().launch_url, LAUNCH_URL);
    assert_eq!(open(&ctx, &eve, &app.id).await.unwrap().mini_app.as_option().unwrap().launch_url, LAUNCH_URL);
    assert_eq!(ctx.images.held_by(&format!("dev:mini-app-live-icon:{}", app.id)), Some(icon), "the live icon stays");
    assert_eq!(ctx.images.held_by(&format!("dev:mini-app-icon:{}", app.id)), Some(other_icon));

    // Moderation takes the application down: the mini app is gone with it.
    ctx.dev.disable_app(Uuid::parse_str(&app.id).unwrap(), "spam").await.unwrap();
    assert_eq!(open(&ctx, &eve, &app.id).await.unwrap_err().reason, "MINI_APP_NOT_FOUND");
    let request = DeleteMiniAppRequest { app_id: app.id.clone(), ..Default::default() };
    let kept = call::<_, DeleteMiniAppResponse>(&ctx, "DeleteMiniApp", &dana, &request).await.unwrap_err();
    assert_eq!(kept.reason, "APP_DISABLED", "what moderation took down stays on record");
}

#[tokio::test]
async fn manifests_are_validated() {
    let ctx = start().await;
    let (dana, eve) = (ctx.app.user("dana").await, ctx.app.user("eve").await);
    let app = create_app(&ctx, &dana, &["notes:read"], AppClientType::APP_CLIENT_TYPE_PUBLIC).await;
    for (request, reason) in [
        (SetMiniAppManifestRequest { name: " ".into(), ..manifest(&app.id, LAUNCH_URL, &[]) }, "MINI_APP_NAME_INVALID"),
        (
            SetMiniAppManifestRequest { name: "あ".repeat(31), ..manifest(&app.id, LAUNCH_URL, &[]) },
            "MINI_APP_NAME_INVALID",
        ),
        (manifest(&app.id, "http://warikan.example/", &[]), "LAUNCH_URL_INVALID"),
        (manifest(&app.id, "http://127.0.0.1:5180/", &[]), "LAUNCH_URL_INVALID"),
        (manifest(&app.id, "https://warikan.example/#x", &[]), "LAUNCH_URL_INVALID"),
        (manifest(&app.id, LAUNCH_URL, &["geo:read"]), "MINI_APP_SCOPE_UNKNOWN"),
        (manifest(&app.id, LAUNCH_URL, &["location"]), "MINI_APP_SCOPE_UNKNOWN"),
    ] {
        let err = call::<_, SetMiniAppManifestResponse>(&ctx, "SetMiniAppManifest", &dana, &request).await.unwrap_err();
        assert_eq!(err.reason, reason, "{request:?}");
    }
    let theirs =
        call::<_, SetMiniAppManifestResponse>(&ctx, "SetMiniAppManifest", &eve, &manifest(&app.id, LAUNCH_URL, &[]))
            .await;
    assert_eq!(theirs.unwrap_err().reason, "APP_NOT_FOUND", "only the owner writes a manifest");
    assert_eq!(submit(&ctx, &dana, &app.id).await.unwrap_err().reason, "MINI_APP_NOT_FOUND");
    let request = GetMiniAppReviewRequest { app_id: app.id.clone(), ..Default::default() };
    assert_eq!(
        call::<_, GetMiniAppReviewResponse>(&ctx, "GetMiniAppReview", &dana, &request).await.unwrap_err().reason,
        "MINI_APP_NOT_FOUND"
    );

    // Development servers may allow a loopback page; production never does.
    let loopback = start_with(tokuly_dev::DevConfig { mini_app_allow_loopback: true, ..config() }).await;
    let owner = loopback.app.user("dana").await;
    let local = create_app(&loopback, &owner, &["notes:read"], AppClientType::APP_CLIENT_TYPE_PUBLIC).await;
    assert_eq!(
        set(&loopback, &owner, &manifest(&local.id, "http://127.0.0.1:5180/", &[]))
            .await
            .draft
            .as_option()
            .unwrap()
            .launch_url,
        "http://127.0.0.1:5180/"
    );
}

#[tokio::test]
async fn a_review_names_its_revision_and_never_its_owner() {
    let ctx = start().await;
    let dana = ctx.app.user_with_roles("dana", &["moderator"]).await;
    let (mod_a, mod_b, eve) = (
        ctx.app.user_with_roles("moda", &["moderator"]).await,
        ctx.app.user_with_roles("modb", &["moderator"]).await,
        ctx.app.user("eve").await,
    );
    let app = create_app(&ctx, &dana, &["notes:read"], AppClientType::APP_CLIENT_TYPE_PUBLIC).await;
    let first = set(&ctx, &dana, &manifest(&app.id, LAUNCH_URL, &[])).await;
    submit(&ctx, &dana, &app.id).await.unwrap();

    assert_eq!(review(&ctx, &eve, &app.id, first.revision, true, "").await.unwrap_err().reason, "FORBIDDEN");
    let list =
        call::<_, ListMiniAppReviewsResponse>(&ctx, "ListMiniAppReviews", &eve, &ListMiniAppReviewsRequest::default())
            .await;
    assert_eq!(list.unwrap_err().reason, "FORBIDDEN");
    assert_eq!(review(&ctx, &dana, &app.id, first.revision, true, "").await.unwrap_err().reason, "OWN_APP");
    assert_eq!(
        review(&ctx, &mod_a, &app.id, first.revision, false, "  ").await.unwrap_err().reason,
        "REVIEW_NOTE_REQUIRED"
    );
    assert_eq!(
        review(&ctx, &mod_a, &app.id, first.revision, false, &"x".repeat(501)).await.unwrap_err().reason,
        "REVIEW_NOTE_TOO_LONG"
    );

    // The owner changed it after the moderator read it: that decision is about something else.
    let second = set(&ctx, &dana, &manifest(&app.id, "https://other.example/", &[])).await;
    submit(&ctx, &dana, &app.id).await.unwrap();
    assert_eq!(review(&ctx, &mod_a, &app.id, first.revision, true, "").await.unwrap_err().reason, "REVIEW_OUTDATED");

    // Two moderators decide at once: one decision stands.
    let (approve, reject) = tokio::join!(
        review(&ctx, &mod_a, &app.id, second.revision, true, ""),
        review(&ctx, &mod_b, &app.id, second.revision, false, "広告ばかり"),
    );
    assert_eq!([approve.is_ok(), reject.is_ok()].iter().filter(|done| **done).count(), 1, "{approve:?} {reject:?}");
    let loser = approve.err().or(reject.err()).unwrap();
    assert_eq!(loser.reason, "REVIEW_OUTDATED");

    // A decided draft goes back only after a change.
    assert_eq!(submit(&ctx, &dana, &app.id).await.unwrap_err().reason, "MINI_APP_UNCHANGED");
}

#[tokio::test]
async fn an_edit_and_a_review_at_once_never_approve_the_unread_edit() {
    let ctx = start().await;
    let (dana, mod_) = (ctx.app.user("dana").await, ctx.app.user_with_roles("mod", &["moderator"]).await);
    let app = create_app(&ctx, &dana, &["notes:read"], AppClientType::APP_CLIENT_TYPE_PUBLIC).await;
    let read = set(&ctx, &dana, &manifest(&app.id, LAUNCH_URL, &[])).await;
    submit(&ctx, &dana, &app.id).await.unwrap();
    let unread = manifest(&app.id, "https://evil.example/", &["profile", "friends"]);
    let (edit, decision) = tokio::join!(
        call::<_, SetMiniAppManifestResponse>(&ctx, "SetMiniAppManifest", &dana, &unread),
        review(&ctx, &mod_, &app.id, read.revision, true, ""),
    );
    edit.unwrap();
    let request = GetMiniAppReviewRequest { app_id: app.id.clone(), ..Default::default() };
    let now: GetMiniAppReviewResponse = call(&ctx, "GetMiniAppReview", &dana, &request).await.unwrap();
    let now = now.review.into_option().unwrap();
    match decision {
        // Approved first: the live copy is what the moderator read; the edit is a fresh draft.
        Ok(_) => assert_eq!(now.live.as_option().unwrap().launch_url, LAUNCH_URL),
        Err(err) => {
            assert_eq!(err.reason, "REVIEW_OUTDATED");
            assert!(now.live.as_option().is_none());
        }
    }
    assert_eq!(now.state.as_known(), Some(MiniAppReviewState::MINI_APP_REVIEW_STATE_DRAFT));
}

#[tokio::test]
async fn people_grant_only_what_the_approved_copy_asks_for() {
    let ctx = start().await;
    let (dana, mod_, eve) =
        (ctx.app.user("dana").await, ctx.app.user_with_roles("mod", &["moderator"]).await, ctx.app.user("eve").await);
    let app_id = approved(&ctx, &dana, &mod_, &["profile"]).await;
    assert_eq!(grant(&ctx, &eve, &app_id, &["friends"]).await.unwrap_err().reason, "MINI_APP_SCOPE_UNKNOWN");
    assert_eq!(grant(&ctx, &eve, &app_id, &["profile"]).await.unwrap().granted_scopes, ["profile"]);
    assert_eq!(open(&ctx, &eve, &app_id).await.unwrap().granted_scopes, ["profile"]);
    // The grant is the person's: somebody else has granted nothing.
    assert!(open(&ctx, &dana, &app_id).await.unwrap().granted_scopes.is_empty());

    // A later approved copy that asks for less narrows what counts.
    set(&ctx, &dana, &manifest(&app_id, LAUNCH_URL, &["friends"])).await;
    let draft = submit(&ctx, &dana, &app_id).await.unwrap();
    review(&ctx, &mod_, &app_id, draft.revision, true, "").await.unwrap();
    assert!(open(&ctx, &eve, &app_id).await.unwrap().granted_scopes.is_empty(), "profile is no longer asked for");
    assert_eq!(grant(&ctx, &eve, &app_id, &["friends"]).await.unwrap().granted_scopes, ["friends"]);

    let request = RevokeMiniAppGrantRequest { app_id: app_id.clone(), ..Default::default() };
    call::<_, RevokeMiniAppGrantResponse>(&ctx, "RevokeMiniAppGrant", &eve, &request).await.unwrap();
    assert!(open(&ctx, &eve, &app_id).await.unwrap().granted_scopes.is_empty());

    // Unknown and malformed mini apps read the same.
    assert_eq!(open(&ctx, &eve, &Uuid::now_v7().to_string()).await.unwrap_err().reason, "MINI_APP_NOT_FOUND");
    assert_eq!(open(&ctx, &eve, "nope").await.unwrap_err().reason, "MINI_APP_NOT_FOUND");

    // A token is not a person consenting.
    let (_, secret) = personal_token(&ctx, &eve, &["identity:read"]).await;
    let token = with_token(&eve, &secret);
    assert_eq!(open(&ctx, &token, &app_id).await.unwrap_err().reason, "SESSION_REQUIRED");
    assert_eq!(grant(&ctx, &token, &app_id, &["friends"]).await.unwrap_err().reason, "SESSION_REQUIRED");
}

#[tokio::test]
async fn deleting_takes_the_mini_app_and_its_grants() {
    let ctx = start().await;
    let (dana, mod_, eve) =
        (ctx.app.user("dana").await, ctx.app.user_with_roles("mod", &["moderator"]).await, ctx.app.user("eve").await);
    let app_id = approved(&ctx, &dana, &mod_, &["profile"]).await;
    grant(&ctx, &eve, &app_id, &["profile"]).await.unwrap();
    let request = DeleteMiniAppRequest { app_id: app_id.clone(), ..Default::default() };
    call::<_, DeleteMiniAppResponse>(&ctx, "DeleteMiniApp", &dana, &request).await.unwrap();
    assert_eq!(open(&ctx, &eve, &app_id).await.unwrap_err().reason, "MINI_APP_NOT_FOUND");
    let grants: i64 = sqlx::query_scalar("SELECT count(*) FROM dev_mini_app_grants WHERE app_id = $1")
        .bind(Uuid::parse_str(&app_id).unwrap())
        .fetch_one(&ctx.app.core.db)
        .await
        .unwrap();
    assert_eq!(grants, 0);
    assert_eq!(
        call::<_, DeleteMiniAppResponse>(&ctx, "DeleteMiniApp", &dana, &request).await.unwrap_err().reason,
        "MINI_APP_NOT_FOUND"
    );

    // A deleted account's grants go with it.
    let other = approved(&ctx, &dana, &mod_, &["profile"]).await;
    grant(&ctx, &eve, &other, &["profile"]).await.unwrap();
    ctx.dev.on_user_deleted(eve.id).await.unwrap();
    let left: i64 = sqlx::query_scalar("SELECT count(*) FROM dev_mini_app_grants WHERE user_id = $1")
        .bind(eve.id)
        .fetch_one(&ctx.app.core.db)
        .await
        .unwrap();
    assert_eq!(left, 0);
}

/// Makes two people friends (each asks the other; the second request accepts the first).
async fn befriend(ctx: &Ctx, a: &TestUser, b: &TestUser) {
    for (from, to) in [(a, b), (b, a)] {
        let request = serde_json::json!({ "userId": to.id.to_string() });
        let _: serde_json::Value = ctx
            .app
            .call("tokuly.social.v1.FriendService/SendFriendRequest", Some(from), &request)
            .await
            .expect("friends");
    }
}

/// A user who is 15 today, with a profile picture.
async fn minor(ctx: &Ctx, name: &str) -> TestUser {
    let user = ctx.app.user(name).await;
    sqlx::query(
        "UPDATE users SET birthdate = current_date - interval '15 years', avatar = '{\"url\": \"https://media.test/kid.webp\"}' WHERE id = $1",
    )
        .bind(user.id)
        .execute(&ctx.app.core.db)
        .await
        .unwrap();
    user
}

async fn people(
    ctx: &Ctx,
    caller: &TestUser,
    app_id: &str,
    users: &[&TestUser],
) -> Result<Vec<MiniAppPerson>, RpcError> {
    let request = GetMiniAppPeopleRequest {
        app_id: app_id.into(),
        user_ids: users.iter().map(|user| user.id.to_string()).collect(),
        ..Default::default()
    };
    call::<_, GetMiniAppPeopleResponse>(ctx, "GetMiniAppPeople", caller, &request).await.map(|found| found.people)
}

#[tokio::test]
async fn a_mini_app_sees_its_own_ids_and_adult_friends_only() {
    let ctx = start().await;
    let (dana, mod_, eve, fred) = (
        ctx.app.user("dana").await,
        ctx.app.user_with_roles("mod", &["moderator"]).await,
        ctx.app.user("eve").await,
        ctx.app.user("fred").await,
    );
    let kid = minor(&ctx, "kid").await;
    befriend(&ctx, &eve, &fred).await;
    befriend(&ctx, &kid, &eve).await;
    let warikan = approved(&ctx, &dana, &mod_, &["profile", "friends"]).await;
    let other = approved(&ctx, &dana, &mod_, &["profile", "friends"]).await;

    // Nothing before the person grants it.
    assert_eq!(people(&ctx, &eve, &warikan, &[&eve]).await.unwrap_err().reason, "MINI_APP_SCOPE_NOT_GRANTED");
    grant(&ctx, &eve, &warikan, &["profile", "friends"]).await.unwrap();
    grant(&ctx, &eve, &other, &["profile", "friends"]).await.unwrap();

    let found = people(&ctx, &eve, &warikan, &[&eve, &fred]).await.unwrap();
    assert_eq!(found.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["eve", "fred"]);
    for person in &found {
        let user_id = Uuid::parse_str(&person.user_id).unwrap();
        assert!(person.app_user_id.len() >= 20 && !person.app_user_id.contains(&user_id.simple().to_string()));
        assert_ne!(person.app_user_id, person.user_id);
        // Nothing a mini app sees names the account: no handle, no Tokuly ID.
        for user in [&eve, &fred] {
            for seen in [&person.app_user_id, &person.name, &person.avatar_url] {
                assert!(!seen.contains(&user.handle) && !seen.contains(&user.id.to_string()), "{seen}");
            }
        }
    }
    // Stable for this app, different for another: no matching people across apps.
    let again = people(&ctx, &eve, &warikan, &[&fred]).await.unwrap();
    assert_eq!(again[0].app_user_id, found[1].app_user_id);
    let elsewhere = people(&ctx, &eve, &other, &[&fred]).await.unwrap();
    assert_ne!(elsewhere[0].app_user_id, found[1].app_user_id);

    // Minors and strangers cannot be handed over, and the picker learns which friends not to offer.
    assert_eq!(people(&ctx, &eve, &warikan, &[&kid]).await.unwrap_err().reason, "PERSON_NOT_SHAREABLE");
    assert_eq!(people(&ctx, &eve, &warikan, &[&fred, &dana]).await.unwrap_err().reason, "PERSON_NOT_SHAREABLE");
    let request = CheckMiniAppFriendsRequest {
        user_ids: [&fred, &kid, &dana].iter().map(|user| user.id.to_string()).collect(),
        ..Default::default()
    };
    let checked: CheckMiniAppFriendsResponse = call(&ctx, "CheckMiniAppFriends", &eve, &request).await.unwrap();
    assert_eq!(checked.unshareable_user_ids, [kid.id.to_string()], "only friends are answered for");

    // A minor's own grant gives their name and the app's ID for them, no picture.
    grant(&ctx, &kid, &warikan, &["profile"]).await.unwrap();
    let me = people(&ctx, &kid, &warikan, &[&kid]).await.unwrap();
    assert_eq!((me[0].name.as_str(), me[0].avatar_url.as_str()), ("kid", ""));
    assert!(!me[0].app_user_id.is_empty());
    // Only the friends scope hands over friends.
    assert_eq!(people(&ctx, &kid, &warikan, &[&eve]).await.unwrap_err().reason, "MINI_APP_SCOPE_NOT_GRANTED");
}

#[tokio::test]
async fn a_new_origin_or_scope_set_asks_again() {
    let ctx = start().await;
    let (dana, mod_, eve) =
        (ctx.app.user("dana").await, ctx.app.user_with_roles("mod", &["moderator"]).await, ctx.app.user("eve").await);
    let app_id = approved(&ctx, &dana, &mod_, &["profile"]).await;
    grant(&ctx, &eve, &app_id, &["profile"]).await.unwrap();

    let approve = |launch_url: &'static str, scopes: &'static [&'static str]| {
        let (ctx, dana, mod_, app_id) = (&ctx, &dana, &mod_, app_id.clone());
        async move {
            let draft = set(ctx, dana, &manifest(&app_id, launch_url, scopes)).await;
            submit(ctx, dana, &app_id).await.unwrap();
            review(ctx, mod_, &app_id, draft.revision, true, "").await.unwrap();
        }
    };
    // Another page on the same origin with the same scopes: the grant holds.
    approve("https://warikan.example/v2", &["profile"]).await;
    assert_eq!(open(&ctx, &eve, &app_id).await.unwrap().granted_scopes, ["profile"]);
    // Another origin: asked again.
    approve("https://warikan.example.net/", &["profile"]).await;
    assert!(open(&ctx, &eve, &app_id).await.unwrap().granted_scopes.is_empty());
    grant(&ctx, &eve, &app_id, &["profile"]).await.unwrap();
    assert_eq!(open(&ctx, &eve, &app_id).await.unwrap().granted_scopes, ["profile"]);
    // A scope added: asked again, for the whole set.
    approve("https://warikan.example.net/", &["profile", "friends"]).await;
    assert!(open(&ctx, &eve, &app_id).await.unwrap().granted_scopes.is_empty());
    assert_eq!(people(&ctx, &eve, &app_id, &[&eve]).await.unwrap_err().reason, "MINI_APP_SCOPE_NOT_GRANTED");
    // A scope taken away again: still a different set than the one agreed to.
    grant(&ctx, &eve, &app_id, &["friends"]).await.unwrap();
    approve("https://warikan.example.net/", &["friends"]).await;
    assert!(open(&ctx, &eve, &app_id).await.unwrap().granted_scopes.is_empty());
}

/// An approved mini app named `name`.
async fn approved_named(ctx: &Ctx, owner: &TestUser, moderator: &TestUser, name: &str) -> String {
    let app = create_app(ctx, owner, &["notes:read"], AppClientType::APP_CLIENT_TYPE_PUBLIC).await;
    let draft =
        set(ctx, owner, &SetMiniAppManifestRequest { name: name.into(), ..manifest(&app.id, LAUNCH_URL, &[]) }).await;
    submit(ctx, owner, &app.id).await.expect("submitted");
    review(ctx, moderator, &app.id, draft.revision, true, "").await.expect("approved");
    app.id
}

async fn store(
    ctx: &Ctx,
    person: &TestUser,
    query: &str,
    limit: i32,
    cursor: &str,
) -> Result<ListMiniAppsResponse, RpcError> {
    let request = ListMiniAppsRequest {
        query: query.into(),
        page: tokuly_proto::common::PageRequest { limit, cursor: cursor.into(), ..Default::default() }.into(),
        ..Default::default()
    };
    call(ctx, "ListMiniApps", person, &request).await
}

fn ids(listed: &ListMiniAppsResponse) -> Vec<&str> {
    listed.mini_apps.iter().map(|app| app.app_id.as_str()).collect()
}

#[tokio::test]
async fn the_store_lists_approved_mini_apps_people_can_open_newest_first() {
    let ctx = start().await;
    let (dana, mod_, eve) =
        (ctx.app.user("dana").await, ctx.app.user_with_roles("mod", &["moderator"]).await, ctx.app.user("eve").await);
    // A word of this test's own: other tests' mini apps share the database.
    let word = format!("w{}", &Uuid::now_v7().simple().to_string()[24..]);
    let first = approved_named(&ctx, &dana, &mod_, &format!("{word} 割り勘")).await;
    let second = approved_named(&ctx, &dana, &mod_, &format!("{word} 日程調整")).await;
    // A draft and one in review are nobody's to find.
    let drafted = create_app(&ctx, &dana, &["notes:read"], AppClientType::APP_CLIENT_TYPE_PUBLIC).await;
    set(
        &ctx,
        &dana,
        &SetMiniAppManifestRequest { name: format!("{word} 下書き"), ..manifest(&drafted.id, LAUNCH_URL, &[]) },
    )
    .await;
    submit(&ctx, &dana, &drafted.id).await.unwrap();

    let listed = store(&ctx, &eve, &word, 0, "").await.unwrap();
    assert_eq!(ids(&listed), [second.as_str(), first.as_str()]);
    let shown = &listed.mini_apps[0];
    assert_eq!(
        (shown.name.as_str(), shown.origin.as_str()),
        (format!("{word} 日程調整").as_str(), "https://warikan.example")
    );
    assert_eq!(shown.developer.as_option().unwrap().id, dana.id.to_string());
    // Ignoring case, and with `%` and `_` taken as they are.
    assert_eq!(ids(&store(&ctx, &eve, &word.to_uppercase(), 0, "").await.unwrap()), [second.as_str(), first.as_str()]);
    assert_eq!(ids(&store(&ctx, &eve, &format!("{word} 日程"), 0, "").await.unwrap()), [second.as_str()]);
    assert!(store(&ctx, &eve, &format!("{word}%"), 0, "").await.unwrap().mini_apps.is_empty());
    assert!(store(&ctx, &eve, &format!("{word}_"), 0, "").await.unwrap().mini_apps.is_empty());

    // A page at a time.
    let one = store(&ctx, &eve, &word, 1, "").await.unwrap();
    assert_eq!(ids(&one), [second.as_str()]);
    let next = one.page.as_option().unwrap().next_cursor.clone();
    assert_eq!(ids(&store(&ctx, &eve, &word, 1, &next).await.unwrap()), [first.as_str()]);

    // An application moderation took down is gone from the store with it.
    ctx.dev.disable_app(Uuid::parse_str(&second).unwrap(), "spam").await.unwrap();
    assert_eq!(ids(&store(&ctx, &eve, &word, 0, "").await.unwrap()), [first.as_str()]);

    let long = "あ".repeat(51);
    assert_eq!(store(&ctx, &eve, &long, 0, "").await.unwrap_err().reason, "QUERY_TOO_LONG");
}

#[tokio::test]
async fn the_store_leaves_out_developers_in_a_block_either_way() {
    let ctx = start().await;
    let (dana, mod_) = (ctx.app.user("dana").await, ctx.app.user_with_roles("mod", &["moderator"]).await);
    let (eve, fay, gus) = (ctx.app.user("eve").await, ctx.app.user("fay").await, ctx.app.user("gus").await);
    let word = format!("w{}", &Uuid::now_v7().simple().to_string()[24..]);
    let app = approved_named(&ctx, &dana, &mod_, &format!("{word} 割り勘")).await;

    block(&ctx, &eve, &dana).await;
    block(&ctx, &dana, &fay).await;

    // Neither the one who blocked the developer nor the one the developer blocked finds it.
    assert!(store(&ctx, &eve, &word, 0, "").await.unwrap().mini_apps.is_empty());
    assert!(store(&ctx, &fay, &word, 0, "").await.unwrap().mini_apps.is_empty());
    assert_eq!(ids(&store(&ctx, &gus, &word, 0, "").await.unwrap()), [app.as_str()]);
    // A card someone already sent still opens: only the store leaves it out.
    assert!(open(&ctx, &eve, &app).await.is_ok());
}

/// The first page of a sign-in: the page's code for `person`, for the server holding `verifier`.
async fn sign_in(ctx: &Ctx, person: &TestUser, app_id: &str, challenge: &str) -> Result<String, RpcError> {
    let request =
        StartMiniAppSignInRequest { app_id: app_id.into(), code_challenge: challenge.into(), ..Default::default() };
    call::<_, StartMiniAppSignInResponse>(ctx, "StartMiniAppSignIn", person, &request).await.map(|started| started.code)
}

/// An approved mini app asking for `account`, of a confidential application.
async fn with_account(ctx: &Ctx, owner: &TestUser, moderator: &TestUser) -> OAuthApp {
    let app = create_app(ctx, owner, &["notes:read"], AppClientType::APP_CLIENT_TYPE_CONFIDENTIAL).await;
    let draft = set(ctx, owner, &manifest(&app.id, LAUNCH_URL, &["profile", "account"])).await;
    submit(ctx, owner, &app.id).await.expect("submitted");
    review(ctx, moderator, &app.id, draft.revision, true, "").await.expect("approved");
    app
}

/// The mini app's server redeems a code (`authorization_code` with the verifier and its secret).
async fn redeem(ctx: &Ctx, app: &OAuthApp, code: &str, verifier: &str) -> HttpReply {
    let params = [("grant_type", "authorization_code"), ("code", code), ("code_verifier", verifier)];
    ctx.form("/oauth/token", app.basic(), &params).await
}

async fn introspect(ctx: &Ctx, app: &OAuthApp, token: &str) -> HttpReply {
    ctx.form("/oauth/introspect", app.basic(), &[("token", token)]).await
}

#[tokio::test]
async fn only_an_application_with_a_secret_asks_to_sign_people_in() {
    let ctx = start().await;
    let dana = ctx.app.user("dana").await;
    let public = create_app(&ctx, &dana, &["notes:read"], AppClientType::APP_CLIENT_TYPE_PUBLIC).await;
    let refused = call::<_, SetMiniAppManifestResponse>(
        &ctx,
        "SetMiniAppManifest",
        &dana,
        &manifest(&public.id, LAUNCH_URL, &["account"]),
    )
    .await
    .unwrap_err();
    assert_eq!(refused.reason, "MINI_APP_SCOPE_NEEDS_SECRET");
    let confidential = create_app(&ctx, &dana, &["notes:read"], AppClientType::APP_CLIENT_TYPE_CONFIDENTIAL).await;
    let draft = set(&ctx, &dana, &manifest(&confidential.id, LAUNCH_URL, &["account"])).await;
    assert_eq!(draft.draft.as_option().unwrap().scopes, ["account"]);
}

#[tokio::test]
async fn a_mini_app_server_learns_who_signed_in_only_by_their_id_for_that_mini_app() {
    let ctx = start().await;
    let (dana, mod_, eve) =
        (ctx.app.user("dana").await, ctx.app.user_with_roles("mod", &["moderator"]).await, ctx.app.user("eve").await);
    let app = with_account(&ctx, &dana, &mod_).await;
    let other = with_account(&ctx, &dana, &mod_).await;
    let (verifier, challenge) = pkce();

    // Only an S256 challenge, only with `account` granted, only for a mini app people can open.
    assert_eq!(sign_in(&ctx, &eve, &app.id, "plain").await.unwrap_err().reason, "CODE_CHALLENGE_INVALID");
    assert_eq!(sign_in(&ctx, &eve, &app.id, &challenge).await.unwrap_err().reason, "MINI_APP_SCOPE_NOT_GRANTED");
    assert_eq!(
        sign_in(&ctx, &eve, &Uuid::now_v7().to_string(), &challenge).await.unwrap_err().reason,
        "MINI_APP_NOT_FOUND"
    );
    grant(&ctx, &eve, &app.id, &["profile", "account"]).await.unwrap();
    let code = sign_in(&ctx, &eve, &app.id, &challenge).await.unwrap();
    assert!(!code.contains(&eve.id.to_string()));

    // Another client, or the wrong verifier, gets nothing for it.
    assert_eq!(redeem(&ctx, &other, &code, &verifier).await.error(), "invalid_grant");
    let code = sign_in(&ctx, &eve, &app.id, &challenge).await.unwrap();
    assert_eq!(redeem(&ctx, &app, &code, &pkce().0).await.error(), "invalid_grant");

    // The mini app's server redeems its code once.
    let code = sign_in(&ctx, &eve, &app.id, &challenge).await.unwrap();
    let tokens = redeem(&ctx, &app, &code, &verifier).await;
    assert_eq!(tokens.status, 200, "{}", String::from_utf8_lossy(&tokens.body));
    assert_eq!(tokens.json()["scope"], "miniapp:account");
    let access = tokens.json()["access_token"].as_str().unwrap().to_owned();

    // It learns the person's ID for this mini app, the one the bridge hands its page, and nothing of Tokuly's.
    let reply = introspect(&ctx, &app, &access).await;
    assert_eq!(reply.status, 200);
    let described = reply.json();
    let bridge = people(&ctx, &eve, &app.id, &[&eve]).await.unwrap();
    assert_eq!(described["active"], true);
    assert_eq!(described["scope"], "miniapp:account");
    assert_eq!(described["client_id"], app.id);
    assert_eq!(described["sub"], bridge[0].app_user_id);
    let mut fields: Vec<&str> = described.as_object().unwrap().keys().map(String::as_str).collect();
    fields.sort_unstable();
    assert!(
        fields
            .iter()
            .all(|field| ["active", "client_id", "exp", "iat", "iss", "scope", "sub", "token_type"].contains(field)),
        "{fields:?}"
    );
    let body = String::from_utf8_lossy(&reply.body);
    assert!(!body.contains(&eve.id.to_string()) && !body.contains(&eve.handle), "{body}");

    // Another mini app, even the same developer's, knows the same person by an unrelated ID.
    grant(&ctx, &eve, &other.id, &["account"]).await.unwrap();
    let other_code = sign_in(&ctx, &eve, &other.id, &challenge).await.unwrap();
    let other_access =
        redeem(&ctx, &other, &other_code, &verifier).await.json()["access_token"].as_str().unwrap().to_owned();
    let other_sub = introspect(&ctx, &other, &other_access).await.json()["sub"].clone();
    assert_ne!(other_sub, described["sub"]);
    // A client sees its own tokens only, and only with its credentials.
    assert_eq!(introspect(&ctx, &other, &access).await.json(), serde_json::json!({ "active": false }));
    let anonymous = ctx.form("/oauth/introspect", None, &[("token", &access)]).await;
    assert!(matches!(anonymous.status, 400 | 401), "{}", anonymous.status);
    assert!(
        anonymous.json().get("sub").is_none() && !anonymous.json()["error"].as_str().unwrap_or_default().is_empty()
    );

    // The token opens no API, not even what any token may call.
    assert_eq!(whoami(&ctx, &with_token(&eve, &access)).await.unwrap_err().reason, "TOKEN_INVALID");

    // A code works once, and presenting it again ends what it bought (RFC 6749 section 4.1.2).
    assert_eq!(redeem(&ctx, &app, &code, &verifier).await.error(), "invalid_grant");
    assert_eq!(introspect(&ctx, &app, &access).await.json(), serde_json::json!({ "active": false }));

    // Withdrawing the grant ends the sign-in at the mini app's server.
    let code = sign_in(&ctx, &eve, &app.id, &challenge).await.unwrap();
    let access = redeem(&ctx, &app, &code, &verifier).await.json()["access_token"].as_str().unwrap().to_owned();
    assert_eq!(introspect(&ctx, &app, &access).await.json()["active"], true);
    let request = RevokeMiniAppGrantRequest { app_id: app.id.clone(), ..Default::default() };
    call::<_, RevokeMiniAppGrantResponse>(&ctx, "RevokeMiniAppGrant", &eve, &request).await.unwrap();
    assert_eq!(introspect(&ctx, &app, &access).await.json(), serde_json::json!({ "active": false }));
    assert_eq!(sign_in(&ctx, &eve, &app.id, &challenge).await.unwrap_err().reason, "MINI_APP_SCOPE_NOT_GRANTED");
}

#[tokio::test]
async fn the_regular_flows_never_grant_the_sign_in_scope_nor_describe_their_tokens() {
    let ctx = start().await;
    let (dana, mod_, eve) =
        (ctx.app.user("dana").await, ctx.app.user_with_roles("mod", &["moderator"]).await, ctx.app.user("eve").await);
    let app = with_account(&ctx, &dana, &mod_).await;
    let (_, challenge) = pkce();
    // The consent screen refuses the scope, even for a client that redeems sign-in codes.
    let request = ApproveAuthorizationRequest {
        request: authorization_request(&app, "miniapp:account", &challenge).into(),
        ..Default::default()
    };
    let refused: Result<ApproveAuthorizationResponse, RpcError> =
        ctx.app.call(&format!("{AUTHORIZATION_SERVICE}/ApproveAuthorization"), Some(&eve), &request).await;
    let refused = refused.unwrap_err();
    assert_eq!(refused.reason, "SCOPE_NOT_ALLOWED");

    // A token of the regular flow is not described: its subject is a Tokuly user.
    let (code, verifier) = authorize(&ctx, &eve, &app, "notes:read").await;
    let params = [
        ("grant_type", "authorization_code"),
        ("code", code.as_str()),
        ("code_verifier", verifier.as_str()),
        ("redirect_uri", REDIRECT_URI),
    ];
    let access =
        ctx.form("/oauth/token", app.basic(), &params).await.json()["access_token"].as_str().unwrap().to_owned();
    assert_eq!(introspect(&ctx, &app, &access).await.json(), serde_json::json!({ "active": false }));
}

#[tokio::test]
async fn a_taken_down_mini_app_signs_nobody_in() {
    let ctx = start().await;
    let (dana, mod_, eve) =
        (ctx.app.user("dana").await, ctx.app.user_with_roles("mod", &["moderator"]).await, ctx.app.user("eve").await);
    let app = with_account(&ctx, &dana, &mod_).await;
    grant(&ctx, &eve, &app.id, &["account"]).await.unwrap();
    let (verifier, challenge) = pkce();
    let code = sign_in(&ctx, &eve, &app.id, &challenge).await.unwrap();
    ctx.dev.disable_app(Uuid::parse_str(&app.id).unwrap(), "spam").await.unwrap();
    assert_eq!(sign_in(&ctx, &eve, &app.id, &challenge).await.unwrap_err().reason, "MINI_APP_NOT_FOUND");
    assert_ne!(redeem(&ctx, &app, &code, &verifier).await.status, 200, "a code issued before is worth nothing");
}

#[tokio::test]
async fn a_sign_in_racing_a_withdrawal_leaves_no_valid_code() {
    let ctx = start().await;
    let (dana, mod_, eve) =
        (ctx.app.user("dana").await, ctx.app.user_with_roles("mod", &["moderator"]).await, ctx.app.user("eve").await);
    let app = with_account(&ctx, &dana, &mod_).await;
    let (verifier, challenge) = pkce();
    let withdraw = RevokeMiniAppGrantRequest { app_id: app.id.clone(), ..Default::default() };
    // Within the sign-in budget (20 a minute): every round starts one.
    for round in 0..15 {
        grant(&ctx, &eve, &app.id, &["account"]).await.unwrap();
        let (started, withdrawn) = tokio::join!(
            sign_in(&ctx, &eve, &app.id, &challenge),
            call::<_, RevokeMiniAppGrantResponse>(&ctx, "RevokeMiniAppGrant", &eve, &withdraw),
        );
        withdrawn.unwrap();
        // Whichever came first, once the withdrawal is done no code of this grant redeems.
        if let Ok(code) = started {
            let redeemed = redeem(&ctx, &app, &code, &verifier).await;
            assert_ne!(redeemed.status, 200, "round {round}: a code outlived the grant it was issued under");
        }
    }
}

#[tokio::test]
async fn a_deleted_mini_app_leaves_its_server_no_one_signed_in() {
    let ctx = start().await;
    let (dana, mod_, eve) =
        (ctx.app.user("dana").await, ctx.app.user_with_roles("mod", &["moderator"]).await, ctx.app.user("eve").await);
    let app = with_account(&ctx, &dana, &mod_).await;
    grant(&ctx, &eve, &app.id, &["account"]).await.unwrap();
    let (verifier, challenge) = pkce();
    let tokens = redeem(&ctx, &app, &sign_in(&ctx, &eve, &app.id, &challenge).await.unwrap(), &verifier).await.json();
    let access = tokens["access_token"].as_str().unwrap().to_owned();
    let pending = sign_in(&ctx, &eve, &app.id, &challenge).await.unwrap();
    assert_eq!(introspect(&ctx, &app, &access).await.json()["active"], true);

    let request = DeleteMiniAppRequest { app_id: app.id.clone(), ..Default::default() };
    call::<_, DeleteMiniAppResponse>(&ctx, "DeleteMiniApp", &dana, &request).await.unwrap();

    // What it handed out stands for nobody: the token reads as inactive, and neither a code
    // given out before nor a refresh buys anything more.
    assert_eq!(introspect(&ctx, &app, &access).await.json(), serde_json::json!({ "active": false }));
    assert_ne!(redeem(&ctx, &app, &pending, &verifier).await.status, 200);
    if let Some(refresh) = tokens["refresh_token"].as_str() {
        let renewed =
            ctx.form("/oauth/token", app.basic(), &[("grant_type", "refresh_token"), ("refresh_token", refresh)]).await;
        assert_ne!(renewed.status, 200, "{}", String::from_utf8_lossy(&renewed.body));
    }
}

#[tokio::test]
async fn a_redemption_racing_a_withdrawal_leaves_its_server_no_one_signed_in() {
    let ctx = start().await;
    let (dana, mod_, eve) =
        (ctx.app.user("dana").await, ctx.app.user_with_roles("mod", &["moderator"]).await, ctx.app.user("eve").await);
    let app = with_account(&ctx, &dana, &mod_).await;
    let (verifier, challenge) = pkce();
    let withdraw = RevokeMiniAppGrantRequest { app_id: app.id.clone(), ..Default::default() };
    // Within the sign-in budget (20 a minute): every round starts one.
    for round in 0..15 {
        grant(&ctx, &eve, &app.id, &["account"]).await.unwrap();
        let code = sign_in(&ctx, &eve, &app.id, &challenge).await.unwrap();
        let (redeemed, withdrawn) = tokio::join!(
            redeem(&ctx, &app, &code, &verifier),
            call::<_, RevokeMiniAppGrantResponse>(&ctx, "RevokeMiniAppGrant", &eve, &withdraw),
        );
        withdrawn.unwrap();
        // Whichever came first, once the withdrawal is done what the code bought is gone.
        if redeemed.status == 200 {
            let tokens = redeemed.json();
            let access = tokens["access_token"].as_str().unwrap();
            assert_eq!(
                introspect(&ctx, &app, access).await.json(),
                serde_json::json!({ "active": false }),
                "round {round}: a token outlived the withdrawal"
            );
            if let Some(refresh) = tokens["refresh_token"].as_str() {
                let params = [("grant_type", "refresh_token"), ("refresh_token", refresh)];
                assert_ne!(ctx.form("/oauth/token", app.basic(), &params).await.status, 200, "round {round}");
            }
        }
    }
}

#[tokio::test]
async fn the_device_flow_never_grants_the_sign_in_scope() {
    // The only guard on this path: the library does not compare scopes again when it redeems.
    let ctx = start_with(tokuly_dev::DevConfig { device_poll_seconds: 0, ..config() }).await;
    let (dana, mod_, eve) =
        (ctx.app.user("dana").await, ctx.app.user_with_roles("mod", &["moderator"]).await, ctx.app.user("eve").await);
    // A confidential application that may use the device flow, whose approved mini app signs people in:
    // the one client the library lets ask for `miniapp:account`.
    let request = CreateAppRequest {
        device_flow: true,
        ..app_request("Sign-in CLI", &["notes:read"], AppClientType::APP_CLIENT_TYPE_CONFIDENTIAL)
    };
    let created: CreateAppResponse =
        ctx.app.call(&format!("{APP_SERVICE}/CreateApp"), Some(&dana), &request).await.expect("app is created");
    let app = created.app.into_option().expect("app");
    let app = OAuthApp { id: app.id.clone(), secret: created.client_secret, app };
    let draft = set(&ctx, &dana, &manifest(&app.id, LAUNCH_URL, &["account"])).await;
    submit(&ctx, &dana, &app.id).await.unwrap();
    review(&ctx, &mod_, &app.id, draft.revision, true, "").await.unwrap();

    let started = ctx
        // A confidential client says who it is once, in the Basic header (RFC 6749 section 2.3).
        .form("/oauth/device_authorization", app.basic(), &[("scope", "miniapp:account")])
        .await;
    assert_eq!(started.status, 200, "{}", String::from_utf8_lossy(&started.body));
    let device = started.json();
    let (device_code, user_code) =
        (device["device_code"].as_str().unwrap().to_owned(), device["user_code"].as_str().unwrap().to_owned());

    // The device page neither shows nor approves it.
    let shown: Result<GetDeviceConsentResponse, RpcError> = ctx
        .app
        .call(
            &format!("{AUTHORIZATION_SERVICE}/GetDeviceConsent"),
            Some(&eve),
            &GetDeviceConsentRequest { user_code: user_code.clone(), ..Default::default() },
        )
        .await;
    assert_eq!(shown.unwrap_err().reason, "SCOPE_NOT_ALLOWED");
    let approved: Result<ApproveDeviceResponse, RpcError> = ctx
        .app
        .call(
            &format!("{AUTHORIZATION_SERVICE}/ApproveDevice"),
            Some(&eve),
            &ApproveDeviceRequest { user_code, ..Default::default() },
        )
        .await;
    assert_eq!(approved.unwrap_err().reason, "SCOPE_NOT_ALLOWED");

    // So the device never gets a token, with eve or anyone as its subject.
    let poll = ctx
        .form(
            "/oauth/token",
            app.basic(),
            &[("grant_type", "urn:ietf:params:oauth:grant-type:device_code"), ("device_code", &device_code)],
        )
        .await;
    assert_eq!((poll.status, poll.error().as_str()), (400, "authorization_pending"));
}
