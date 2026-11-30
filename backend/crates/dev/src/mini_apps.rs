//! Mini apps (`dev_mini_apps`): an application's web page that people open
//! inside Tokuly. `MiniAppService` is the owner's manifest and the person's
//! grant; `MiniAppReviewService` is staff approving a manifest.
//!
//! What runs is the approved copy (`live_*`), taken from the draft at the
//! moment of approval, so an edit is reviewed before anyone sees it. The
//! bridge itself runs in the clients (`docs/miniapps.md`): the server keeps
//! the manifest, its review and what each person granted.
use std::{collections::HashSet, time::Duration};

use connectrpc::{RequestContext, ServiceRequest, ServiceResult};
use tokuly_core::{
    db,
    outbound::{self, Localized, NotificationRequest},
    prelude::*,
};
use tokuly_proto::{
    common::{Image, LocalizedText},
    dev::*,
};

use crate::{
    Dev,
    apps::{AppRow, is_loopback_literal},
    clean_name, clean_text,
    images::ImageChange,
};

const MAX_PAGE_SIZE: i64 = 100;
const MAX_URL_LEN: usize = 2000;
/// Mini apps on one page of the store; each is checked to be usable on its own.
const MAX_STORE_PAGE_SIZE: i64 = 30;
/// Characters of a store search.
const MAX_QUERY_LEN: usize = 50;
const MODERATOR: &str = "moderator";

/// The mini-app scopes: what the bridge may hand a mini app, in the words
/// people agree to. `(scope, ja, en)`.
pub const SCOPES: &[(&str, &str, &str)] = &[
    (
        "profile",
        "あなたの表示名とアイコンを見る（このアプリ専用のIDつき。ユーザー名は見えません）",
        "See your display name and picture, with an ID of yours for this app only (never your username)",
    ),
    (
        "friends",
        "あなたがその都度選んだ友達の表示名とアイコンを見る（友達リストは見えません）",
        "See the display name and picture of the friends you pick each time (never your friend list)",
    ),
    (
        "account",
        "このアプリのサーバーが、このアプリ専用のIDであなたを確認できるようにする（Tokulyのアカウントは使えません）",
        "Let this app's server recognise you by your ID for this app (it cannot use your Tokuly account)",
    ),
];

/// The scope whose sign-in the mini app's own server redeems (`StartMiniAppSignIn`).
pub(crate) const ACCOUNT: &str = "account";
/// Sign-ins one person starts per minute, across mini apps.
const SIGN_INS_PER_MINUTE: u32 = 20;

fn describe(scopes: &[String]) -> Vec<MiniAppScope> {
    SCOPES
        .iter()
        .filter(|(scope, ..)| scopes.iter().any(|asked| asked == scope))
        .map(|(scope, ja, en)| MiniAppScope {
            scope: (*scope).to_owned(),
            description: LocalizedText { ja: (*ja).to_owned(), en: (*en).to_owned(), ..Default::default() }.into(),
            ..Default::default()
        })
        .collect()
}

/// Known scopes, each once, in catalogue order (`MINI_APP_SCOPE_UNKNOWN`).
fn check_scopes(scopes: &[String]) -> AppResult<Vec<String>> {
    if let Some(unknown) = scopes.iter().find(|asked| !SCOPES.iter().any(|(scope, ..)| scope == asked)) {
        bail!(invalid, "MINI_APP_SCOPE_UNKNOWN", "{unknown:?} is not a mini-app scope");
    }
    Ok(SCOPES
        .iter()
        .filter(|(scope, ..)| scopes.iter().any(|asked| asked == scope))
        .map(|(scope, ..)| (*scope).to_owned())
        .collect())
}

/// Checks a launch URL and returns it with its origin: `https` on a domain
/// that is not Tokuly's own (nor under it), or `http` on a loopback address
/// where development allows it. No credentials, no fragment.
pub(crate) fn launch_url(input: &str, allow_loopback: bool, tokuly_host: &str) -> AppResult<(String, String)> {
    let invalid = |why: &str| AppError::invalid("LAUNCH_URL_INVALID", format!("the launch URL {why}"));
    let input = input.trim();
    if input.is_empty() || input.len() > MAX_URL_LEN {
        return Err(invalid("must be 1-2000 characters"));
    }
    let url = url::Url::parse(input).map_err(|_| invalid("is not an absolute URL"))?;
    if !url.username().is_empty() || url.password().is_some() {
        return Err(invalid("must not contain credentials"));
    }
    if url.fragment().is_some() {
        return Err(invalid("must not have a fragment"));
    }
    match url.scheme() {
        "https" => {
            // The origin goes into the page's `frame-src`: a plain host name,
            // nothing a policy would read as a pattern, and no trailing dot
            // (the same site under another name).
            let domain = url.domain().ok_or_else(|| invalid("must name a domain"))?;
            if domain.ends_with('.') || !domain.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'.') {
                return Err(invalid("must name a plain domain"));
            }
            let tokuly = tokuly_host.to_ascii_lowercase();
            if domain == tokuly || domain.ends_with(&format!(".{tokuly}")) {
                return Err(invalid("must not be on Tokuly's own site"));
            }
        }
        "http" if allow_loopback && is_loopback_literal(&url) => {}
        _ => return Err(invalid("must use https")),
    }
    Ok((input.to_owned(), url.origin().ascii_serialization()))
}

fn image(icon: &Option<serde_json::Value>) -> Option<Image> {
    icon.as_ref().and_then(|json| serde_json::from_value(json.clone()).ok())
}

fn icon_holder(app_id: Uuid) -> String {
    format!("dev:mini-app-icon:{app_id}")
}

/// Keeps the approved copy's icon alive while the draft's changes.
fn live_icon_holder(app_id: Uuid) -> String {
    format!("dev:mini-app-live-icon:{app_id}")
}

/// The approved copy of a mini app, as far as grants are concerned.
struct Approved {
    app_id: Uuid,
    origin: String,
    scopes: Vec<String>,
}

impl Approved {
    fn is_what_was_agreed(&self, origin: &str, scopes: &[String]) -> bool {
        let sorted = |scopes: &[String]| {
            let mut scopes = scopes.to_vec();
            scopes.sort();
            scopes
        };
        origin == self.origin && sorted(scopes) == sorted(&self.scopes)
    }
}

#[derive(Debug, Clone, sqlx::FromRow)]
struct MiniAppRow {
    app_id: Uuid,
    name: String,
    icon: Option<serde_json::Value>,
    launch_url: String,
    scopes: Vec<String>,
    revision: i32,
    review_state: String,
    review_note: String,
    submitted_at: Option<Time>,
    reviewed_at: Option<Time>,
    live_name: Option<String>,
    live_icon: Option<serde_json::Value>,
    live_launch_url: Option<String>,
    live_scopes: Option<Vec<String>>,
    approved_at: Option<Time>,
}

const SELECT: &str =
    "SELECT app_id, name, icon, launch_url, scopes, revision, review_state, review_note, submitted_at, reviewed_at,
        live_name, live_icon, live_launch_url, live_scopes, approved_at FROM dev_mini_apps";

impl MiniAppRow {
    fn state(&self) -> MiniAppReviewState {
        match self.review_state.as_str() {
            "in_review" => MiniAppReviewState::MINI_APP_REVIEW_STATE_IN_REVIEW,
            "approved" => MiniAppReviewState::MINI_APP_REVIEW_STATE_APPROVED,
            "rejected" => MiniAppReviewState::MINI_APP_REVIEW_STATE_REJECTED,
            _ => MiniAppReviewState::MINI_APP_REVIEW_STATE_DRAFT,
        }
    }

    fn live(&self) -> Option<MiniAppManifest> {
        Some(MiniAppManifest {
            name: self.live_name.clone()?,
            icon: image(&self.live_icon).into(),
            launch_url: self.live_launch_url.clone()?,
            scopes: self.live_scopes.clone()?,
            ..Default::default()
        })
    }

    fn to_review(&self, app: PublicApp) -> MiniAppReview {
        MiniAppReview {
            app_id: self.app_id.to_string(),
            app: app.into(),
            draft: MiniAppManifest {
                name: self.name.clone(),
                icon: image(&self.icon).into(),
                launch_url: self.launch_url.clone(),
                scopes: self.scopes.clone(),
                ..Default::default()
            }
            .into(),
            state: self.state().into(),
            revision: self.revision,
            review_note: self.review_note.clone(),
            submitted_at: opt_ts(self.submitted_at),
            reviewed_at: opt_ts(self.reviewed_at),
            live: self.live().into(),
            approved_at: opt_ts(self.approved_at),
            ..Default::default()
        }
    }
}

/// The approved copy `live` of application `app_id`, as people open it.
fn mini_app(app_id: Uuid, live: MiniAppManifest, developer: tokuly_proto::common::UserSummary) -> MiniApp {
    let origin = url::Url::parse(&live.launch_url).map(|url| url.origin().ascii_serialization()).unwrap_or_default();
    MiniApp {
        app_id: app_id.to_string(),
        name: live.name,
        icon: live.icon,
        launch_url: live.launch_url,
        origin,
        scopes: describe(&live.scopes),
        developer: developer.into(),
        ..Default::default()
    }
}

impl Dev {
    async fn mini_app_row(&self, app_id: Uuid) -> AppResult<Option<MiniAppRow>> {
        Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!("{SELECT} WHERE app_id = $1")))
            .bind(app_id)
            .fetch_optional(&self.core.db)
            .await?)
    }

    async fn review_for_owner(&self, app: &AppRow) -> AppResult<MiniAppReview> {
        let row =
            self.mini_app_row(app.id).await?.or_not_found("MINI_APP_NOT_FOUND", "this application has no mini app")?;
        let owner = tokuly_identity::summary(&self.core, app.owner_id).await?;
        Ok(row.to_review(app.to_public(owner)))
    }

    /// An application of `owner` that moderation has not taken down.
    async fn active_owned_app(&self, app_id: &str, owner: Uuid) -> AppResult<AppRow> {
        let app = self.owned_app(parse_id(app_id)?, owner).await?;
        ensure!(app.is_active(), precondition, "APP_DISABLED", "this application was disabled by moderation");
        Ok(app)
    }

    /// An approved mini app people may open, with its copy as they open it.
    async fn openable_mini_app(&self, app_id: &str) -> AppResult<(MiniApp, Approved)> {
        let not_found = || AppError::not_found("MINI_APP_NOT_FOUND", "mini app not found");
        let app_id = Uuid::parse_str(app_id).map_err(|_| not_found())?;
        let app = self.find_app(app_id).await?.filter(|app| app.is_usable(&self.identity)).ok_or_else(not_found)?;
        let live = self.mini_app_row(app_id).await?.and_then(|row| row.live()).ok_or_else(not_found)?;
        let developer = tokuly_identity::summary(&self.core, app.owner_id).await?;
        let scopes = live.scopes.clone();
        let mini_app = mini_app(app_id, live, developer);
        let approved = Approved { app_id, origin: mini_app.origin.clone(), scopes };
        Ok((mini_app, approved))
    }

    /// What `user_id` granted the approved copy. A grant given for another
    /// origin or another set of scopes counts for nothing: the person is asked again.
    async fn granted_scopes(&self, approved: &Approved, user_id: Uuid) -> AppResult<Vec<String>> {
        let grant: Option<(Vec<String>, String, Vec<String>)> = sqlx::query_as(
            "SELECT scopes, for_origin, for_scopes FROM dev_mini_app_grants WHERE app_id = $1 AND user_id = $2",
        )
        .bind(approved.app_id)
        .bind(user_id)
        .fetch_optional(&self.core.db)
        .await?;
        let Some((granted, for_origin, for_scopes)) = grant else { return Ok(Vec::new()) };
        if !approved.is_what_was_agreed(&for_origin, &for_scopes) {
            return Ok(Vec::new());
        }
        let granted: HashSet<String> = granted.into_iter().collect();
        Ok(approved.scopes.iter().filter(|scope| granted.contains(*scope)).cloned().collect())
    }

    /// The members of `candidates` who are friends of `user_id`; nobody
    /// while the server has not connected the social domain.
    async fn friends_among(&self, user_id: Uuid, candidates: &[Uuid]) -> AppResult<HashSet<Uuid>> {
        let friendships = self.friendships.read().clone();
        match friendships {
            Some(friendships) => friendships.friends_among(user_id, candidates).await,
            None => Ok(HashSet::new()),
        }
    }

    /// The ID `user_id` has for this mini app: a keyed hash, so mini apps
    /// cannot match people across each other or with Tokuly's IDs.
    pub(crate) fn app_user_id(&self, app_id: Uuid, user_id: Uuid) -> String {
        let mac = self.core.keys.mac("dev.mini-app.person", format!("{app_id}:{user_id}").as_bytes());
        tokuly_core::keys::b64url(&mac[..16])
    }

    /// Releases what a mini app holds, on the caller's transaction (its
    /// application is being deleted, or the mini app is).
    pub(crate) async fn release_mini_app_icons(&self, tx: &mut sqlx::PgConnection, app_id: Uuid) -> AppResult<()> {
        if let Ok(images) = self.images() {
            images.release(tx, &icon_holder(app_id)).await?;
            images.release(tx, &live_icon_holder(app_id)).await?;
        }
        Ok(())
    }
}

#[protovalidate_buffa::connect_impl]
impl MiniAppService for Dev {
    async fn list_mini_app_scopes(
        &self,
        _ctx: RequestContext,
        _request: ServiceRequest<'_, ListMiniAppScopesRequest>,
    ) -> ServiceResult<ListMiniAppScopesResponse> {
        handle(async {
            let all: Vec<String> = SCOPES.iter().map(|(scope, ..)| (*scope).to_owned()).collect();
            ok(ListMiniAppScopesResponse { scopes: describe(&all), ..Default::default() })
        })
        .await
    }

    async fn get_mini_app_review(
        &self,
        ctx: RequestContext,
        request: ServiceRequest<'_, GetMiniAppReviewRequest>,
    ) -> ServiceResult<GetMiniAppReviewResponse> {
        handle(async {
            let owner = ctx.require_session()?.user_id;
            let app = self.owned_app(parse_id(request.app_id)?, owner).await?;
            ok(GetMiniAppReviewResponse { review: self.review_for_owner(&app).await?.into(), ..Default::default() })
        })
        .await
    }

    async fn set_mini_app_manifest(
        &self,
        ctx: RequestContext,
        request: ServiceRequest<'_, SetMiniAppManifestRequest>,
    ) -> ServiceResult<SetMiniAppManifestResponse> {
        handle(async {
            let owner = ctx.require_session()?.user_id;
            let req = request.to_owned_message();
            let app = self.active_owned_app(&req.app_id, owner).await?;
            let name = clean_name(&req.name, 30, "MINI_APP_NAME_INVALID", "the mini app's name")?;
            let (launch_url, _) =
                launch_url(&req.launch_url, self.cfg.mini_app_allow_loopback, &self.core.cfg.public_host())?;
            let scopes = check_scopes(&req.scopes)?;
            ensure!(
                app.confidential || !scopes.iter().any(|scope| scope == ACCOUNT),
                precondition,
                "MINI_APP_SCOPE_NEEDS_SECRET",
                "`account` needs an application with a client secret: its server redeems the sign-in"
            );
            self.core.cache.rate_limit(&format!("dev-mini-app-update:{owner}"), 60, Duration::from_secs(3600)).await?;
            // Looked up before the transaction: it reads through the pool.
            let icon = ImageChange::resolve(self, owner, req.icon_asset_id.as_deref()).await?;
            let mut tx = self.core.db.begin().await?;
            // Any change is a new revision to review; a review under way is abandoned.
            sqlx::query(
                "INSERT INTO dev_mini_apps (app_id, name, launch_url, scopes) VALUES ($1, $2, $3, $4)
                 ON CONFLICT (app_id) DO UPDATE
                    SET name = EXCLUDED.name, launch_url = EXCLUDED.launch_url, scopes = EXCLUDED.scopes,
                        revision = dev_mini_apps.revision + 1, review_state = 'draft', review_note = '',
                        submitted_at = NULL, reviewed_at = NULL, reviewed_by = NULL",
            )
            .bind(app.id)
            .bind(&name)
            .bind(&launch_url)
            .bind(&scopes)
            .execute(&mut *tx)
            .await?;
            if let Some(icon) = icon.apply(self, &mut tx, &icon_holder(app.id)).await? {
                sqlx::query("UPDATE dev_mini_apps SET icon = $2 WHERE app_id = $1")
                    .bind(app.id)
                    .bind(icon)
                    .execute(&mut *tx)
                    .await?;
            }
            tx.commit().await?;
            ok(SetMiniAppManifestResponse { review: self.review_for_owner(&app).await?.into(), ..Default::default() })
        })
        .await
    }

    async fn submit_mini_app(
        &self,
        ctx: RequestContext,
        request: ServiceRequest<'_, SubmitMiniAppRequest>,
    ) -> ServiceResult<SubmitMiniAppResponse> {
        handle(async {
            let owner = ctx.require_session()?.user_id;
            let app = self.active_owned_app(request.app_id, owner).await?;
            let row = self
                .mini_app_row(app.id)
                .await?
                .or_not_found("MINI_APP_NOT_FOUND", "this application has no mini app")?;
            match row.review_state.as_str() {
                "in_review" => {}
                "draft" => {
                    self.core
                        .cache
                        .rate_limit(&format!("dev-mini-app-submit:{}", app.id), 10, Duration::from_secs(86_400))
                        .await?;
                    // Only the revision just read: an edit in between is a draft of its own.
                    sqlx::query(
                        "UPDATE dev_mini_apps SET review_state = 'in_review', submitted_at = now()
                         WHERE app_id = $1 AND revision = $2 AND review_state = 'draft'",
                    )
                    .bind(app.id)
                    .bind(row.revision)
                    .execute(&self.core.db)
                    .await?;
                }
                _ => bail!(precondition, "MINI_APP_UNCHANGED", "change the manifest before submitting it again"),
            }
            ok(SubmitMiniAppResponse { review: self.review_for_owner(&app).await?.into(), ..Default::default() })
        })
        .await
    }

    async fn delete_mini_app(
        &self,
        ctx: RequestContext,
        request: ServiceRequest<'_, DeleteMiniAppRequest>,
    ) -> ServiceResult<DeleteMiniAppResponse> {
        handle(async {
            let owner = ctx.require_session()?.user_id;
            // What moderation took down stays on record, its mini app included.
            let app = self.active_owned_app(request.app_id, owner).await?;
            let mut tx = self.core.db.begin().await?;
            let deleted =
                sqlx::query("DELETE FROM dev_mini_apps WHERE app_id = $1").bind(app.id).execute(&mut *tx).await?;
            ensure!(deleted.rows_affected() == 1, not_found, "MINI_APP_NOT_FOUND", "this application has no mini app");
            self.release_mini_app_icons(&mut tx, app.id).await?;
            tx.commit().await?;
            ok(DeleteMiniAppResponse::default())
        })
        .await
    }

    async fn get_mini_app(
        &self,
        ctx: RequestContext,
        request: ServiceRequest<'_, GetMiniAppRequest>,
    ) -> ServiceResult<GetMiniAppResponse> {
        handle(async {
            let user_id = ctx.require_session()?.user_id;
            // Its own budget: every card in a chat asks, and that must not use up the consent screens'.
            self.limit_consent(user_id, "mini-app-view", 300).await?;
            let (mini_app, approved) = self.openable_mini_app(request.app_id).await?;
            let granted_scopes = self.granted_scopes(&approved, user_id).await?;
            ok(GetMiniAppResponse { mini_app: mini_app.into(), granted_scopes, ..Default::default() })
        })
        .await
    }

    async fn start_mini_app_sign_in(
        &self,
        ctx: RequestContext,
        request: ServiceRequest<'_, StartMiniAppSignInRequest>,
    ) -> ServiceResult<StartMiniAppSignInResponse> {
        handle(async {
            let (user_id, session_id) = ctx.require_session().map(|auth| (auth.user_id, auth.session_id))?;
            ensure!(
                crate::sign_ins::is_s256_challenge(request.code_challenge),
                invalid,
                "CODE_CHALLENGE_INVALID",
                "the code challenge is not an S256 challenge"
            );
            self.core
                .cache
                .rate_limit(&format!("dev-mini-app-sign-in:{user_id}"), SIGN_INS_PER_MINUTE, Duration::from_secs(60))
                .await?;
            let (_, approved) = self.openable_mini_app(request.app_id).await?;
            let granted = self.granted_scopes(&approved, user_id).await?;
            ensure!(
                granted.iter().any(|scope| scope == ACCOUNT),
                denied,
                "MINI_APP_SCOPE_NOT_GRANTED",
                "the person has not let this mini app's server recognise them"
            );
            // The application may have given up its secret since the manifest was approved.
            let app = self
                .find_app(approved.app_id)
                .await?
                .ok_or_else(|| AppError::not_found("MINI_APP_NOT_FOUND", "mini app not found"))?;
            ensure!(
                app.confidential,
                precondition,
                "MINI_APP_SCOPE_NEEDS_SECRET",
                "this mini app's application has no client secret"
            );
            let code = self.issue_sign_in_code(approved.app_id, user_id, session_id, request.code_challenge).await?;
            // A withdrawal deletes the grant, then the codes. Asked again now that the code is
            // in the store: either this sees the grant gone and takes the code back, or the code
            // was there before the grant went and the withdrawal removes it. Never a valid code
            // for a grant that is gone (no lock is held across the two stores).
            if !self.granted_scopes(&approved, user_id).await?.iter().any(|scope| scope == ACCOUNT) {
                self.withdraw_sign_in_code(&code).await?;
                bail!(denied, "MINI_APP_SCOPE_NOT_GRANTED", "the person has just withdrawn this mini app");
            }
            ok(StartMiniAppSignInResponse { code, ..Default::default() })
        })
        .await
    }

    async fn list_mini_apps(
        &self,
        ctx: RequestContext,
        request: ServiceRequest<'_, ListMiniAppsRequest>,
    ) -> ServiceResult<ListMiniAppsResponse> {
        handle(async {
            let user_id = ctx.require_session()?.user_id;
            // A search runs as the person types (debounced by the clients).
            self.limit_consent(user_id, "mini-app-store", 120).await?;
            let query = request.query.trim();
            ensure!(
                query.chars().count() <= MAX_QUERY_LEN,
                invalid,
                "QUERY_TOO_LONG",
                "a search is at most 50 characters"
            );
            let page = Page::from_view(request.page.as_option(), MAX_STORE_PAGE_SIZE);
            let after: Option<(Time, Uuid)> = page.decode()?;
            let (after_at, after_id) = after.unzip();
            let pattern = (!query.is_empty()).then(|| db::like_contains(&query.to_lowercase()));
            let mut rows: Vec<MiniAppRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
                "{SELECT} WHERE live_name IS NOT NULL AND approved_at IS NOT NULL
                   AND ($1::text IS NULL OR lower(live_name) LIKE $1 ESCAPE '\\')
                   AND ($2::timestamptz IS NULL OR (approved_at, app_id) < ($2, $3))
                 ORDER BY approved_at DESC, app_id DESC LIMIT $4"
            )))
            .bind(pattern)
            .bind(after_at)
            .bind(after_id)
            .bind(page.fetch())
            .fetch_all(&self.core.db)
            .await?;
            let info = page.finish(&mut rows, |row| (row.approved_at.unwrap_or_default(), row.app_id));
            // An application taken down, or whose owner cannot use Tokuly, is left out as it
            // is everywhere else: as if it did not exist.
            let mut usable = Vec::with_capacity(rows.len());
            for row in rows {
                if let Some(app) = self.find_app(row.app_id).await?.filter(|app| app.is_usable(&self.identity)) {
                    usable.push((row, app.owner_id));
                }
            }
            // Nor does anyone find the mini apps of a developer they blocked or who blocked them.
            let owners: Vec<Uuid> = usable.iter().map(|(_, owner)| *owner).collect();
            let hidden = self.identity.hidden_among(user_id, &owners).await?;
            usable.retain(|(_, owner)| !hidden.contains(owner));
            let owners: Vec<Uuid> = usable.iter().map(|(_, owner)| *owner).collect();
            let developers = tokuly_identity::summaries(&self.core, &owners).await?;
            let mini_apps = usable
                .into_iter()
                .filter_map(|(row, owner)| Some(mini_app(row.app_id, row.live()?, developers.get(&owner)?.clone())))
                .collect();
            ok(ListMiniAppsResponse { mini_apps, page: info.into(), ..Default::default() })
        })
        .await
    }

    async fn grant_mini_app(
        &self,
        ctx: RequestContext,
        request: ServiceRequest<'_, GrantMiniAppRequest>,
    ) -> ServiceResult<GrantMiniAppResponse> {
        handle(async {
            let user_id = ctx.require_session()?.user_id;
            self.limit_consent(user_id, "approve", 30).await?;
            let req = request.to_owned_message();
            let (_, approved) = self.openable_mini_app(&req.app_id).await?;
            if let Some(extra) = req.scopes.iter().find(|scope| !approved.scopes.contains(scope)) {
                bail!(invalid, "MINI_APP_SCOPE_UNKNOWN", "this mini app does not ask for {extra:?}");
            }
            // Added to an earlier grant for the same approved origin and scopes;
            // one given for anything else is replaced.
            sqlx::query(
                "INSERT INTO dev_mini_app_grants (app_id, user_id, scopes, for_origin, for_scopes) VALUES ($1, $2, $3, $4, $5)
                 ON CONFLICT (app_id, user_id) DO UPDATE
                    SET scopes = CASE
                            WHEN dev_mini_app_grants.for_origin = EXCLUDED.for_origin
                             AND dev_mini_app_grants.for_scopes @> EXCLUDED.for_scopes
                             AND dev_mini_app_grants.for_scopes <@ EXCLUDED.for_scopes
                            THEN (SELECT array_agg(DISTINCT s ORDER BY s) FROM unnest(dev_mini_app_grants.scopes || EXCLUDED.scopes) AS s)
                            ELSE EXCLUDED.scopes END,
                        for_origin = EXCLUDED.for_origin, for_scopes = EXCLUDED.for_scopes, updated_at = now()",
            )
            .bind(approved.app_id)
            .bind(user_id)
            .bind(&req.scopes)
            .bind(&approved.origin)
            .bind(&approved.scopes)
            .execute(&self.core.db)
            .await?;
            let granted_scopes = self.granted_scopes(&approved, user_id).await?;
            ok(GrantMiniAppResponse { granted_scopes, ..Default::default() })
        })
        .await
    }

    async fn revoke_mini_app_grant(
        &self,
        ctx: RequestContext,
        request: ServiceRequest<'_, RevokeMiniAppGrantRequest>,
    ) -> ServiceResult<RevokeMiniAppGrantResponse> {
        handle(async {
            let user_id = ctx.require_session()?.user_id;
            if let Ok(app_id) = Uuid::parse_str(request.app_id) {
                sqlx::query("DELETE FROM dev_mini_app_grants WHERE app_id = $1 AND user_id = $2")
                    .bind(app_id)
                    .bind(user_id)
                    .execute(&self.core.db)
                    .await?;
                // Its server's sign-in ends with it, after the grant is gone: a sign-in started
                // meanwhile either sees the grant gone or left its code for this to remove
                // (the store revokes by client and person:
                // the application's other tokens for this person go too, the safe side).
                self.revoke_sign_ins(app_id, user_id).await?;
            }
            ok(RevokeMiniAppGrantResponse::default())
        })
        .await
    }

    async fn get_mini_app_people(
        &self,
        ctx: RequestContext,
        request: ServiceRequest<'_, GetMiniAppPeopleRequest>,
    ) -> ServiceResult<GetMiniAppPeopleResponse> {
        handle(async {
            let user_id = ctx.require_session()?.user_id;
            let req = request.to_owned_message();
            let people = parse_ids(&req.user_ids)?;
            self.core.cache.rate_limit(&format!("dev-mini-app-people:{user_id}"), 60, Duration::from_secs(60)).await?;
            let (_, approved) = self.openable_mini_app(&req.app_id).await?;
            let granted = self.granted_scopes(&approved, user_id).await?;
            let has = |scope: &str| granted.iter().any(|granted| granted == scope);
            let others: Vec<Uuid> = people.iter().copied().filter(|id| *id != user_id).collect();
            ensure!(
                (others.len() == people.len() || has("profile")) && (others.is_empty() || has("friends")),
                denied,
                "MINI_APP_SCOPE_NOT_GRANTED",
                "the person has not granted what this needs"
            );
            if !others.is_empty() {
                let friends = self.friends_among(user_id, &others).await?;
                let minors = tokuly_identity::age::minors_among(&self.core, &others).await?;
                ensure!(
                    others.iter().all(|id| friends.contains(id) && !minors.contains(id)),
                    not_found,
                    "PERSON_NOT_SHAREABLE",
                    "only friends who are adults can be handed to a mini app"
                );
            }
            // The caller as a minor: their name and the app's ID for them, no picture.
            let caller_is_minor =
                people.contains(&user_id) && tokuly_identity::age::is_minor(&self.core, user_id).await?;
            let summaries = tokuly_identity::summaries(&self.core, &people).await?;
            let people = people
                .iter()
                .map(|id| {
                    let user = tokuly_identity::users::pick(&summaries, *id);
                    let picture = !(*id == user_id && caller_is_minor);
                    MiniAppPerson {
                        user_id: id.to_string(),
                        app_user_id: self.app_user_id(approved.app_id, *id),
                        // The display name only: never the handle, even where there is no name.
                        name: user.display_name.clone(),
                        avatar_url: user
                            .avatar
                            .as_option()
                            .filter(|_| picture)
                            .map(|image| image.url.clone())
                            .unwrap_or_default(),
                        ..Default::default()
                    }
                })
                .collect();
            ok(GetMiniAppPeopleResponse { people, ..Default::default() })
        })
        .await
    }

    async fn check_mini_app_friends(
        &self,
        ctx: RequestContext,
        request: ServiceRequest<'_, CheckMiniAppFriendsRequest>,
    ) -> ServiceResult<CheckMiniAppFriendsResponse> {
        handle(async {
            let user_id = ctx.require_session()?.user_id;
            let req = request.to_owned_message();
            let people = parse_ids(&req.user_ids)?;
            self.core.cache.rate_limit(&format!("dev-mini-app-check:{user_id}"), 120, Duration::from_secs(60)).await?;
            // Only about friends: anyone else is not in the picker, and is not answered for.
            let friends = self.friends_among(user_id, &people).await?;
            let asked: Vec<Uuid> = people.into_iter().filter(|id| friends.contains(id)).collect();
            let minors = tokuly_identity::age::minors_among(&self.core, &asked).await?;
            let unshareable_user_ids = asked.iter().filter(|id| minors.contains(id)).map(Uuid::to_string).collect();
            ok(CheckMiniAppFriendsResponse { unshareable_user_ids, ..Default::default() })
        })
        .await
    }
}

#[protovalidate_buffa::connect_impl]
impl MiniAppReviewService for Dev {
    async fn list_mini_app_reviews(
        &self,
        ctx: RequestContext,
        request: ServiceRequest<'_, ListMiniAppReviewsRequest>,
    ) -> ServiceResult<ListMiniAppReviewsResponse> {
        handle(async {
            ctx.require_role(MODERATOR)?;
            let page = Page::from_view(request.page.as_option(), MAX_PAGE_SIZE);
            let after: Option<(Time, Uuid)> = page.decode()?;
            let (after_at, after_id) = after.unzip();
            let mut rows: Vec<MiniAppRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
                "{SELECT} WHERE review_state = 'in_review'
                   AND ($1::timestamptz IS NULL OR (submitted_at, app_id) > ($1, $2))
                 ORDER BY submitted_at, app_id LIMIT $3"
            )))
            .bind(after_at)
            .bind(after_id)
            .bind(page.fetch())
            .fetch_all(&self.core.db)
            .await?;
            let info = page.finish(&mut rows, |row| (row.submitted_at.unwrap_or_default(), row.app_id));
            let app_ids: Vec<Uuid> = rows.iter().map(|row| row.app_id).collect();
            let mut apps = self.public_apps(&app_ids).await?;
            let reviews = rows.iter().filter_map(|row| Some(row.to_review(apps.remove(&row.app_id)?))).collect();
            ok(ListMiniAppReviewsResponse { reviews, page: info.into(), ..Default::default() })
        })
        .await
    }

    async fn review_mini_app(
        &self,
        ctx: RequestContext,
        request: ServiceRequest<'_, ReviewMiniAppRequest>,
    ) -> ServiceResult<ReviewMiniAppResponse> {
        handle(async {
            let moderator = ctx.require_role(MODERATOR)?.user_id;
            let app_id = parse_id(request.app_id)?;
            let note = clean_text(request.note, 500, "REVIEW_NOTE_TOO_LONG", "the note")?;
            ensure!(request.approve || !note.is_empty(), invalid, "REVIEW_NOTE_REQUIRED", "say why it is rejected");
            let app = self.find_app(app_id).await?.or_not_found("MINI_APP_NOT_FOUND", "mini app not found")?;
            ensure!(
                app.owner_id != moderator,
                denied,
                "OWN_APP",
                "a mini app is reviewed by somebody else than its owner"
            );
            self.core.cache.rate_limit(&format!("dev-mini-app-review:{app_id}"), 30, Duration::from_secs(3600)).await?;
            let mut tx = self.core.db.begin().await?;
            // Only the revision the moderator read, and only while it waits.
            let decided: Option<(String, Option<serde_json::Value>)> = sqlx::query_as(
                "UPDATE dev_mini_apps SET review_state = CASE WHEN $3 THEN 'approved' ELSE 'rejected' END,
                        review_note = $4, reviewed_by = $5, reviewed_at = now(),
                        live_name = CASE WHEN $3 THEN name ELSE live_name END,
                        live_icon = CASE WHEN $3 THEN icon ELSE live_icon END,
                        live_launch_url = CASE WHEN $3 THEN launch_url ELSE live_launch_url END,
                        live_scopes = CASE WHEN $3 THEN scopes ELSE live_scopes END,
                        approved_at = CASE WHEN $3 THEN now() ELSE approved_at END
                 WHERE app_id = $1 AND revision = $2 AND review_state = 'in_review'
                 RETURNING name, icon",
            )
            .bind(app_id)
            .bind(request.revision)
            .bind(request.approve)
            .bind(&note)
            .bind(moderator)
            .fetch_optional(&mut *tx)
            .await?;
            let (name, icon) = decided.ok_or_else(|| {
                AppError::precondition("REVIEW_OUTDATED", "the manifest changed or was decided since")
            })?;
            if request.approve
                && let Ok(images) = self.images()
            {
                // The approved copy keeps its icon whatever the draft does next.
                match image(&icon).and_then(|icon| Uuid::parse_str(&icon.asset_id).ok()) {
                    Some(asset_id) => images.hold(&mut tx, asset_id, &live_icon_holder(app_id)).await?,
                    None => images.release(&mut tx, &live_icon_holder(app_id)).await?,
                }
            }
            let (title, body) = if request.approve {
                (
                    Localized::new("ミニアプリが公開されたよ！", "Your mini app is live!"),
                    Localized::new(
                        format!("「{name}」の審査が通りました。チャットから開けます。"),
                        format!("\"{name}\" passed review and can be opened from chats."),
                    ),
                )
            } else {
                (
                    Localized::new("ミニアプリの審査が通りませんでした", "Your mini app was not approved"),
                    Localized::new(format!("「{name}」: {note}"), format!("\"{name}\": {note}")),
                )
            };
            let notice = NotificationRequest::new(
                app.owner_id,
                "dev.mini_app_reviewed",
                title,
                body,
                format!("/developers/apps/{app_id}"),
            )
            .data(serde_json::json!({ "app_id": app_id, "approved": request.approve }));
            outbound::notify(&mut *tx, &notice).await?;
            tx.commit().await?;
            ok(ReviewMiniAppResponse { review: self.review_for_owner(&app).await?.into(), ..Default::default() })
        })
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn launch_urls_are_https_off_tokuly() {
        let (url, origin) = launch_url(" https://warikan.example/app?x=1 ", false, "tokuly.app").unwrap();
        assert_eq!((url.as_str(), origin.as_str()), ("https://warikan.example/app?x=1", "https://warikan.example"));
        assert_eq!(launch_url("https://a.example:8443/", false, "tokuly.app").unwrap().1, "https://a.example:8443");
        for bad in [
            "",
            "http://warikan.example/",
            "https://user:pw@warikan.example/",
            "https://warikan.example/#start",
            "https://tokuly.app/miniapps",
            "https://evil.tokuly.app/",
            "https://TOKULY.app/",
            "https://tokuly.app./",
            "https://*.example/",
            "https://warikan_.example/",
            "https://203.0.113.5/",
            "javascript:alert(1)",
            "data:text/html,hi",
            "/relative",
            "http://127.0.0.1:5180/",
        ] {
            assert_eq!(launch_url(bad, false, "tokuly.app").unwrap_err().reason, "LAUNCH_URL_INVALID", "{bad}");
        }
        // Development: a loopback address, never a name or another host.
        assert_eq!(launch_url("http://127.0.0.1:5180/", true, "localhost").unwrap().1, "http://127.0.0.1:5180");
        for bad in ["http://localhost:5180/", "http://192.168.1.2/"] {
            assert_eq!(launch_url(bad, true, "localhost").unwrap_err().reason, "LAUNCH_URL_INVALID", "{bad}");
        }
    }

    #[test]
    fn scopes_come_from_the_catalogue_once_each() {
        let asked = ["friends", "profile", "friends"].map(str::to_owned);
        assert_eq!(check_scopes(&asked).unwrap(), ["profile", "friends"]);
        assert_eq!(check_scopes(&["geo:read".to_owned()]).unwrap_err().reason, "MINI_APP_SCOPE_UNKNOWN");
        assert!(check_scopes(&[]).unwrap().is_empty());
        assert_eq!(describe(&["friends".to_owned()]).len(), 1);
    }
}
