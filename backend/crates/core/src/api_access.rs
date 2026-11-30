//! Who may call each RPC: what an API token needs, and whether a caller
//! without an account may call it at all.
//!
//! Every RPC of the API is listed here, one by one, with what it takes:
//! reading its domain (`Read` → `<domain>:read`), writing it (`Write` →
//! `<domain>:write`, which includes reading), scopes of other domains as
//! well (`With`: an RPC whose answer carries location needs the location
//! scope whatever package it lives in), any valid token (`Any`), or a
//! signed-in session (`Session`: what a leaked token must never do —
//! obtain or mint credentials, take over or delete the account, move money
//! out, moderate).
//!
//! The second column is the caller: `SignedIn` RPCs answer a caller without
//! an account (or with a token that is no longer valid) before anything in
//! the request is looked at, its rules included (`crate::validation`);
//! `Anyone` RPCs may be called without an account. The handlers check the
//! caller again themselves.
//!
//! The table fails closed: **an RPC that is not listed cannot be called
//! with a token at all.** Nothing is inferred from a name. Whoever adds an
//! RPC adds its line, having looked at what it reads and writes; a test in
//! `tokuly-dev` walks the API's descriptor set and fails for any RPC
//! missing here.
use Caller::{Anyone, SignedIn};
use Rule::{Any, Read, Session, With, Write};

/// Who may call an RPC.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Caller {
    /// Also a caller without an account.
    Anyone,
    /// Only a signed-in caller (a session or a token).
    SignedIn,
}

/// How an RPC may be reached with an API token.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Access {
    /// The token needs every one of these scopes, e.g. `["feed:read", "geo:read"]`.
    Scopes(Vec<String>),
    /// Any valid token may call it, whatever its scopes.
    AnyToken,
    /// No token may call it: it takes an interactive session.
    SessionOnly,
}

#[derive(Clone, Copy)]
enum Rule {
    /// `<domain>:read`.
    Read,
    /// `<domain>:write`.
    Write,
    /// All of the scopes named.
    With(&'static [&'static str]),
    Any,
    Session,
}

/// What a token needs in order to call the RPC at `path`
/// (`/tokuly.<domain>.v1.<Service>/<Method>`, with or without the leading
/// slash). `None` when the path is not a listed RPC: tokens are refused there.
pub fn access_for(path: &str) -> Option<Access> {
    let (service, method) = path.strip_prefix('/').unwrap_or(path).split_once('/')?;
    let (_, methods) = TABLE.iter().find(|(name, _)| *name == service)?;
    let (_, rule, _) = methods.iter().find(|(name, _, _)| *name == method)?;
    let domain = service.strip_prefix("tokuly.")?.split('.').next()?;
    Some(match rule {
        Read => Access::Scopes(vec![format!("{domain}:read")]),
        Write => Access::Scopes(vec![format!("{domain}:write")]),
        With(scopes) => Access::Scopes(scopes.iter().map(|scope| (*scope).to_owned()).collect()),
        Any => Access::AnyToken,
        Session => Access::SessionOnly,
    })
}

/// Who may call the RPC at `path` (as [`access_for`] takes it). `None` when
/// the path is not a listed RPC.
pub fn caller_for(path: &str) -> Option<Caller> {
    let (service, method) = path.strip_prefix('/').unwrap_or(path).split_once('/')?;
    let (_, methods) = TABLE.iter().find(|(name, _)| *name == service)?;
    methods.iter().find(|(name, _, _)| *name == method).map(|(_, _, caller)| *caller)
}

/// Every listed RPC as `(path, access)`, for the API reference and for tests.
pub fn classified() -> impl Iterator<Item = (String, Access)> {
    TABLE.iter().flat_map(|(service, methods)| {
        methods.iter().filter_map(move |(method, _, _)| {
            let path = format!("/{service}/{method}");
            access_for(&path).map(|access| (path, access))
        })
    })
}

#[rustfmt::skip]
const TABLE: &[(&str, &[(&str, Rule, Caller)])] = &[
    ("tokuly.admin.v1.ModerationService", &[
        ("ListCases", Session, SignedIn),
        ("GetCase", Session, SignedIn),
        ("GetReportedProfile", Session, SignedIn),
        ("ListCaseReports", Session, SignedIn),
        ("AssignCase", Session, SignedIn),
        ("AddCaseNote", Session, SignedIn),
        ("ResolveCase", Session, SignedIn),
        ("ReopenCase", Session, SignedIn),
        ("TakedownContent", Session, SignedIn),
        ("ListModerationActions", Session, SignedIn),
    ]),
    ("tokuly.admin.v1.UserAdminService", &[
        ("SearchUsers", Session, SignedIn),
        ("GetUser", Session, SignedIn),
        ("WarnUser", Session, SignedIn),
        ("SuspendUser", Session, SignedIn),
        ("UnsuspendUser", Session, SignedIn),
        ("SetUserVerified", Session, SignedIn),
        ("SetUserRoles", Session, SignedIn),
        ("RevokeUserSessions", Session, SignedIn),
    ]),
    ("tokuly.admin.v1.FeatureFlagService", &[
        ("ListFlags", Session, SignedIn),
        ("CreateFlag", Session, SignedIn),
        ("UpdateFlag", Session, SignedIn),
        ("DeleteFlag", Session, SignedIn),
        ("EvaluateFlags", Session, SignedIn),
    ]),
    ("tokuly.admin.v1.AnnouncementService", &[
        ("ListAnnouncements", Session, Anyone),
        ("GetAnnouncement", Session, Anyone),
        ("ListManagedAnnouncements", Session, SignedIn),
        ("GetManagedAnnouncement", Session, SignedIn),
        ("CreateAnnouncement", Session, SignedIn),
        ("UpdateAnnouncement", Session, SignedIn),
        ("PublishAnnouncement", Session, SignedIn),
        ("UnpublishAnnouncement", Session, SignedIn),
        ("DeleteAnnouncement", Session, SignedIn),
    ]),
    ("tokuly.admin.v1.SystemService", &[
        ("GetServerStats", Session, SignedIn),
        ("ListAuditLog", Session, SignedIn),
        ("ListDeadLetters", Session, SignedIn),
        ("RedriveDeadLetters", Session, SignedIn),
    ]),
    ("tokuly.admin.v1.ServerSettingsService", &[
        ("ListServerSettings", Session, SignedIn),
        ("UpdateServerSetting", Session, SignedIn),
        ("ExportServerSettings", Session, SignedIn),
        ("ListServerSettingChanges", Session, SignedIn),
    ]),
    ("tokuly.ask.v1.QuestionBoxService", &[
        ("GetSettings", Read, SignedIn),
        ("UpdateSettings", Write, SignedIn),
        ("GetBox", Read, Anyone),
        ("AskQuestion", Write, SignedIn),
        ("ListAskedQuestions", Read, SignedIn),
        ("WithdrawQuestion", Write, SignedIn),
        ("ListInbox", Read, SignedIn),
        ("GetInboxCounts", Read, SignedIn),
        ("MarkQuestionsRead", Write, SignedIn),
        ("MoveQuestion", Write, SignedIn),
        ("DeleteQuestion", Write, SignedIn),
        ("AnswerQuestion", Write, SignedIn),
        ("UpdateAnswer", Write, SignedIn),
        ("DeleteAnswer", Write, SignedIn),
        ("ListAnswers", Read, Anyone),
        ("GetQuestion", Read, Anyone),
        ("BlockSender", Write, SignedIn),
        ("ListSenderBlocks", Read, SignedIn),
        ("UnblockSender", Write, SignedIn),
    ]),
    ("tokuly.ask.v1.PromptService", &[
        ("CreatePrompt", Write, SignedIn),
        ("ClosePrompt", Write, SignedIn),
        ("DeletePrompt", Write, SignedIn),
        ("GetPrompt", Read, SignedIn),
        ("ListPrompts", Read, SignedIn),
        ("ListFriendPrompts", Read, SignedIn),
        ("RespondToPrompt", Write, SignedIn),
        ("ListPromptResponses", Read, SignedIn),
        ("ListPublishedResponses", Read, SignedIn),
        ("SetResponsePublished", Write, SignedIn),
        ("ReleaseResponse", Write, SignedIn),
        ("DeleteResponse", Write, SignedIn),
    ]),
    ("tokuly.ask.v1.ComplimentService", &[
        ("GetRound", Read, SignedIn),
        // Deliberately without the wallet scope: finishing a round pays its small
        // reward into the caller's own account, and nothing can be spent here.
        ("Vote", Write, SignedIn),
        ("SkipPoll", Write, SignedIn),
        ("ShufflePoll", Write, SignedIn),
        ("ListFlames", Read, SignedIn),
        ("GetFlameSummary", Read, SignedIn),
        ("MarkFlamesSeen", Write, SignedIn),
        ("BuyHint", With(&["ask:write", "wallet:write"]), SignedIn),
        ("GetTopFlames", Read, SignedIn),
    ]),
    ("tokuly.ask.v1.AskModerationService", &[
        ("InspectQuestion", Session, SignedIn),
        ("InspectPromptResponse", Session, SignedIn),
        ("InspectFlame", Session, SignedIn),
        ("ListPollQuestions", Session, SignedIn),
        ("AddPollQuestion", Session, SignedIn),
        ("SetPollQuestionEnabled", Session, SignedIn),
    ]),
    ("tokuly.chat.v1.ConversationService", &[
        ("GetCapabilities", Read, SignedIn),
        ("OpenDirect", Write, SignedIn),
        ("CreateGroup", Write, SignedIn),
        ("GetConversation", Read, SignedIn),
        ("ListConversations", Read, SignedIn),
        ("UpdateGroup", Write, SignedIn),
        ("ListMembers", Read, SignedIn),
        ("AddMembers", Write, SignedIn),
        ("RemoveMember", Write, SignedIn),
        ("SetMemberRole", Write, SignedIn),
        ("LeaveConversation", Write, SignedIn),
        ("UpdatePreferences", Write, SignedIn),
        ("HideConversation", Write, SignedIn),
        ("RespondToRequest", Write, SignedIn),
        ("MarkRead", Write, SignedIn),
        ("GetUnreadCounts", Read, SignedIn),
    ]),
    ("tokuly.chat.v1.MessageService", &[
        ("SendMessage", Write, SignedIn),
        ("SendHello", Write, SignedIn),
        ("EditMessage", Write, SignedIn),
        ("DeleteMessage", Write, SignedIn),
        ("GetMessage", Read, SignedIn),
        ("ListMessages", Read, SignedIn),
        ("SearchMessages", Read, SignedIn),
        ("ForwardMessages", Write, SignedIn),
        ("AddReaction", Write, SignedIn),
        ("RemoveReaction", Write, SignedIn),
        ("ListReactions", Read, SignedIn),
        ("PinMessage", Write, SignedIn),
        ("UnpinMessage", Write, SignedIn),
        ("ListPinnedMessages", Read, SignedIn),
        ("ListReadReceipts", Read, SignedIn),
        ("ListSharedMedia", Read, SignedIn),
    ]),
    ("tokuly.chat.v1.PovService", &[
        ("RequestPov", Write, SignedIn),
        ("AnswerPov", Write, SignedIn),
        ("DeclinePov", Write, SignedIn),
        ("CancelPov", Write, SignedIn),
        ("SavePov", Write, SignedIn),
    ]),
    ("tokuly.chat.v1.CallService", &[
        ("StartCall", Write, SignedIn),
        ("JoinCall", Write, SignedIn),
        ("DeclineCall", Write, SignedIn),
        ("LeaveCall", Write, SignedIn),
        ("GetCall", Read, SignedIn),
        ("ListCalls", Read, SignedIn),
    ]),
    ("tokuly.chat.v1.AssistService", &[
        ("RewriteDraft", Write, SignedIn),
        ("SuggestReplies", Write, SignedIn),
        ("TranslateMessage", Write, SignedIn),
        ("GetAssistSettings", Read, SignedIn),
        ("ChooseAssistProvider", Write, SignedIn),
        // Storing a credential the server then spends on the user's behalf.
        ("SetOwnApiKey", Session, SignedIn),
        ("RemoveOwnApiKey", Session, SignedIn),
        ("SetAiMessageConsent", Session, SignedIn),
        ("OpenBotConversation", Write, SignedIn),
        // A minors' default, like the consent.
        ("SetBotEnabled", Session, SignedIn),
        ("SetBotToolAllowed", Session, SignedIn),
    ]),
    ("tokuly.chat.v1.AssistAdminService", &[
        ("GetAssistInstance", Session, SignedIn),
        ("UpdateAssistProvider", Session, SignedIn),
        ("SetDefaultAssistProvider", Session, SignedIn),
    ]),
    ("tokuly.dev.v1.TokenService", &[
        ("ListScopes", Any, Anyone),
        ("CreateToken", Session, SignedIn),
        ("ListTokens", Session, SignedIn),
        ("RevokeToken", Session, SignedIn),
        ("GetCurrentToken", Any, SignedIn),
    ]),
    ("tokuly.dev.v1.AppService", &[
        ("CreateApp", Session, SignedIn),
        ("UpdateApp", Session, SignedIn),
        ("GetApp", Session, SignedIn),
        ("ListApps", Session, SignedIn),
        ("DeleteApp", Session, SignedIn),
        ("RotateClientSecret", Session, SignedIn),
        ("ListAppUsers", Session, SignedIn),
    ]),
    ("tokuly.dev.v1.AuthorizationService", &[
        ("GetPublicApp", Session, Anyone),
        ("GetConsent", Session, SignedIn),
        ("ApproveAuthorization", Session, SignedIn),
        ("DenyAuthorization", Session, SignedIn),
        ("GetDeviceConsent", Session, SignedIn),
        ("ApproveDevice", Session, SignedIn),
        ("DenyDevice", Session, SignedIn),
        ("ListAuthorizedApps", Session, SignedIn),
        ("RevokeAuthorizedApp", Session, SignedIn),
    ]),
    ("tokuly.dev.v1.BotService", &[
        ("CreateBot", Session, SignedIn),
        ("GetBot", Session, SignedIn),
        ("ListBots", Session, SignedIn),
        ("UpdateBot", Session, SignedIn),
        ("SetBotDisabled", Session, SignedIn),
        ("DeleteBot", Session, SignedIn),
        ("CreateBotToken", Session, SignedIn),
        ("ListBotTokens", Session, SignedIn),
        ("RevokeBotToken", Session, SignedIn),
        // Handing an account over is not for a token, as minting its credentials is not.
        ("OfferBotTransfer", Session, SignedIn),
        ("ListBotTransfers", Session, SignedIn),
        ("AcceptBotTransfer", Session, SignedIn),
        ("CancelBotTransfer", Session, SignedIn),
    ]),
    ("tokuly.dev.v1.WebhookService", &[
        ("ListEventTypes", Any, Anyone),
        ("CreateWebhook", Session, SignedIn),
        ("UpdateWebhook", Session, SignedIn),
        ("GetWebhook", Read, SignedIn),
        ("ListWebhooks", Read, SignedIn),
        ("DeleteWebhook", Session, SignedIn),
        ("RotateWebhookSecret", Session, SignedIn),
        ("PingWebhook", Session, SignedIn),
        ("ListDeliveries", Read, SignedIn),
        ("GetDelivery", Read, SignedIn),
        ("ReplayDelivery", Session, SignedIn),
    ]),
    // A mini app's manifest, review and grants: a person's consent and a moderator's decision are not for a token.
    ("tokuly.dev.v1.MiniAppService", &[
        ("ListMiniAppScopes", Any, Anyone),
        ("GetMiniAppReview", Session, SignedIn),
        ("SetMiniAppManifest", Session, SignedIn),
        ("SubmitMiniApp", Session, SignedIn),
        ("DeleteMiniApp", Session, SignedIn),
        ("GetMiniApp", Session, SignedIn),
        ("ListMiniApps", Session, SignedIn),
        ("StartMiniAppSignIn", Session, SignedIn),
        ("GrantMiniApp", Session, SignedIn),
        ("RevokeMiniAppGrant", Session, SignedIn),
        ("GetMiniAppPeople", Session, SignedIn),
        ("CheckMiniAppFriends", Session, SignedIn),
    ]),
    ("tokuly.dev.v1.MiniAppReviewService", &[
        ("ListMiniAppReviews", Session, SignedIn),
        ("ReviewMiniApp", Session, SignedIn),
    ]),
    ("tokuly.dev.v1.ReferenceService", &[
        ("ListServices", Any, Anyone),
        ("GetMethod", Any, Anyone),
    ]),
    ("tokuly.dev.v1.UsageService", &[
        ("GetUsage", Read, SignedIn),
    ]),
    ("tokuly.emoji.v1.EmojiService", &[
        ("GetCatalog", Read, Anyone),
        ("GetCatalogChanges", Read, Anyone),
        ("SearchEmoji", Read, Anyone),
        ("ListPopularEmoji", Read, Anyone),
        ("ListNewestEmoji", Read, Anyone),
        ("GetEmoji", Read, Anyone),
        ("ListCategories", Read, Anyone),
        ("ListAuthorEmoji", Read, Anyone),
        ("GetDeck", Read, SignedIn),
        ("SetDeck", Write, SignedIn),
        ("ResetDeck", Write, SignedIn),
        ("RecordUse", Write, SignedIn),
        ("ListRecentEmoji", Read, SignedIn),
        ("ClearRecentEmoji", Write, SignedIn),
    ]),
    ("tokuly.emoji.v1.EmojiSubmissionService", &[
        ("GetSubmitterProfile", Read, SignedIn),
        ("CheckName", Read, SignedIn),
        ("SubmitEmoji", Write, SignedIn),
        ("UpdateSubmission", Write, SignedIn),
        ("WithdrawSubmission", Write, SignedIn),
        ("ListMySubmissions", Read, SignedIn),
    ]),
    ("tokuly.emoji.v1.EmojiAdminService", &[
        ("ListReviewQueue", Session, SignedIn),
        ("ApproveEmoji", Session, SignedIn),
        ("RejectEmoji", Session, SignedIn),
        ("ListEmoji", Session, SignedIn),
        ("AddEmoji", Session, SignedIn),
        ("UpdateEmoji", Session, SignedIn),
        ("DisableEmoji", Session, SignedIn),
        ("EnableEmoji", Session, SignedIn),
        ("DeleteEmoji", Session, SignedIn),
        ("BulkUpdateEmoji", Session, SignedIn),
        ("BulkDeleteEmoji", Session, SignedIn),
        ("SetSubmitterTrusted", Session, SignedIn),
        ("ListTrustedSubmitters", Session, SignedIn),
        ("CreateCategory", Session, SignedIn),
        ("RenameCategory", Session, SignedIn),
        ("ReorderCategories", Session, SignedIn),
        ("DeleteCategory", Session, SignedIn),
        ("StartImport", Session, SignedIn),
        ("GetImport", Session, SignedIn),
        ("ListImports", Session, SignedIn),
        ("StartExport", Session, SignedIn),
        ("GetExport", Session, SignedIn),
        ("ListExports", Session, SignedIn),
    ]),
    ("tokuly.engagement.v1.CommentService", &[
        ("ListComments", Read, Anyone),
        ("ListReplies", Read, Anyone),
        ("GetComment", Read, Anyone),
        ("CreateComment", Write, SignedIn),
        ("UpdateComment", Write, SignedIn),
        ("DeleteComment", Write, SignedIn),
        ("PinComment", Write, SignedIn),
        ("UnpinComment", Write, SignedIn),
        ("SetCommentHeart", Write, SignedIn),
        ("ListMyComments", Read, SignedIn),
    ]),
    ("tokuly.engagement.v1.CommentModerationService", &[
        ("ListReceivedComments", Read, SignedIn),
        ("ApproveComment", Write, SignedIn),
        ("HideComment", Write, SignedIn),
        ("GetModerationSettings", Read, SignedIn),
        ("UpdateModerationSettings", Write, SignedIn),
        ("BlockCommenter", Write, SignedIn),
        ("UnblockCommenter", Write, SignedIn),
        ("ListBlockedCommenters", Read, SignedIn),
    ]),
    ("tokuly.engagement.v1.ReactionService", &[
        ("SetReaction", Write, SignedIn),
        ("RemoveReaction", Write, SignedIn),
        ("ListReactions", Read, Anyone),
        ("ListMyReactions", Read, SignedIn),
        ("GetReactionSettings", Read, SignedIn),
        ("UpdateReactionSettings", Write, SignedIn),
    ]),
    ("tokuly.engagement.v1.BookmarkService", &[
        ("AddBookmark", Write, SignedIn),
        ("RemoveBookmark", Write, SignedIn),
        ("ListBookmarks", Read, SignedIn),
        ("ListCollections", Read, SignedIn),
        ("CreateCollection", Write, SignedIn),
        ("UpdateCollection", Write, SignedIn),
        ("DeleteCollection", Write, SignedIn),
    ]),
    ("tokuly.engagement.v1.EngagementService", &[
        ("GetEngagement", Read, Anyone),
        ("BatchGetEngagement", Read, Anyone),
        ("RecordShare", Write, Anyone),
        ("GetShareStats", Read, SignedIn),
    ]),
    ("tokuly.engagement.v1.ReportService", &[
        ("CreateReport", Write, SignedIn),
        // A report about a chat message quotes it.
        ("ListMyReports", With(&["engagement:read", "chat:read"]), SignedIn),
    ]),
    // Taking the account onto other servers, or giving it a new key, is the
    // person's own decision: an application cannot make it for them.
    ("tokuly.federation.v1.FederationService", &[
        ("GetFederationSettings", Read, SignedIn),
        ("UpdateFederationSettings", Session, SignedIn),
        ("RotateFederationKey", Session, SignedIn),
        ("ListRemoteFollowers", Read, SignedIn),
        ("RemoveRemoteFollower", Write, SignedIn),
        // Following elsewhere is as following here: an application may do it.
        ("LookUpRemoteAccount", Read, SignedIn),
        ("FollowRemoteAccount", Write, SignedIn),
        ("UnfollowRemoteAccount", Write, SignedIn),
        ("ListRemoteFollowing", Read, SignedIn),
        ("BlockRemoteAccount", Write, SignedIn),
        ("UnblockRemoteAccount", Write, SignedIn),
        ("HideRemoteServer", Write, SignedIn),
        ("UnhideRemoteServer", Write, SignedIn),
        ("ListHiddenRemoteServers", Read, SignedIn),
    ]),
    // Moderating other servers is staff work: no token does it.
    ("tokuly.federation.v1.FederationAdminService", &[
        ("ListInstances", Session, SignedIn),
        ("SetInstancePolicy", Session, SignedIn),
        ("ListInstanceActions", Session, SignedIn),
    ]),
    ("tokuly.feed.v1.ActivityService", &[
        ("ListMyActivity", With(&["feed:read", "geo:read"]), SignedIn),
        ("DeleteActivity", Write, SignedIn),
        ("ClearActivity", Write, SignedIn),
        ("ListUserActivity", With(&["feed:read", "geo:read"]), Anyone),
        ("ListFriendsActivity", With(&["feed:read", "geo:read"]), SignedIn),
        ("GetActivityPreferences", Read, SignedIn),
        ("SetActivityKindVisibility", Write, SignedIn),
    ]),
    ("tokuly.feed.v1.MapStoryService", &[
        ("ListMapStories", With(&["feed:read", "geo:read"]), SignedIn),
        ("GetMapStoryTray", With(&["feed:read", "geo:read"]), SignedIn),
        ("MarkMapStorySeen", Write, SignedIn),
    ]),
    ("tokuly.feed.v1.HomeFeedService", &[
        ("ListHomeFeed", With(&["feed:read", "geo:read"]), SignedIn),
    ]),
    ("tokuly.feed.v1.NewsService", &[
        ("ListNews", Read, Anyone),
        ("GetNewsArticle", Read, Anyone),
        ("RecordNewsClick", Write, Anyone),
        ("SendNewsFeedback", Write, SignedIn),
        ("ListNewsTags", Read, Anyone),
        ("ResetNewsInterests", Write, SignedIn),
        ("ListNewsSources", Read, Anyone),
        // What a person lets their clicks be used for: theirs to decide, not an application's.
        ("GetNewsTrainingConsent", Session, SignedIn),
        ("SetNewsTrainingConsent", Session, SignedIn),
    ]),
    ("tokuly.feed.v1.NewsAdminService", &[
        ("ListManagedNewsSources", Session, SignedIn),
        ("CreateNewsSource", Session, SignedIn),
        ("UpdateNewsSource", Session, SignedIn),
        ("DeleteNewsSource", Session, SignedIn),
        ("RefreshNewsSources", Session, SignedIn),
        ("RemoveNewsArticle", Session, SignedIn),
    ]),
    ("tokuly.feed.v1.RecapService", &[
        ("GetRecap", With(&["feed:read", "geo:read"]), SignedIn),
    ]),
    ("tokuly.geo.v1.LocationService", &[
        ("ReportLocations", Write, SignedIn),
        ("StopSharing", Write, SignedIn),
        ("ListFriendLocations", Read, SignedIn),
        ("WatchFriendLocations", Read, SignedIn),
        ("GetMyLocation", Read, SignedIn),
        ("GetGhostSettings", Read, SignedIn),
        ("SetGhostMode", Write, SignedIn),
        ("ListGatherings", Read, SignedIn),
        ("CreateLiveShare", Write, SignedIn),
        ("ListLiveShares", Read, SignedIn),
        ("RevokeLiveShare", Write, SignedIn),
        ("GetLiveShare", Read, Anyone),
        ("WatchLiveShare", Read, Anyone),
    ]),
    ("tokuly.geo.v1.PlaceService", &[
        ("ListMyPlaces", Read, SignedIn),
        ("CreatePlace", Write, SignedIn),
        ("UpdatePlace", Write, SignedIn),
        ("DeletePlace", Write, SignedIn),
        ("GetPlace", Read, SignedIn),
        ("SearchPlaces", Read, SignedIn),
        ("ListPlaceSuggestions", Read, SignedIn),
        ("DismissPlaceSuggestion", Write, SignedIn),
        ("SavePlace", Write, SignedIn),
        ("UnsavePlace", Write, SignedIn),
        ("ListSavedPlaces", Read, SignedIn),
        ("ReverseGeocode", Read, SignedIn),
        ("CheckIn", Write, SignedIn),
    ]),
    ("tokuly.geo.v1.HistoryService", &[
        ("ListVisits", Read, SignedIn),
        ("ListActiveDays", Read, SignedIn),
        ("GetDay", Read, SignedIn),
        ("GetRoute", Read, SignedIn),
        ("SetDayMemo", Write, SignedIn),
        ("ListNights", Read, SignedIn),
        ("GetStats", Read, SignedIn),
        ("DeleteHistory", Write, SignedIn),
    ]),
    ("tokuly.geo.v1.FootprintService", &[
        ("GetCells", Read, SignedIn),
        ("GetStats", Read, SignedIn),
        ("GetLeaderboard", Read, SignedIn),
        ("GetRecap", Read, SignedIn),
    ]),
    // Location history from before Tokuly is more sensitive than live
    // footprints: only the apps themselves bring it in, never a token.
    ("tokuly.geo.v1.ImportService", &[
        ("StartImport", Session, SignedIn),
        ("GetImport", Session, SignedIn),
        ("ListImports", Session, SignedIn),
        ("SetImportShared", Session, SignedIn),
        ("CancelImport", Session, SignedIn),
        ("UndoImport", Session, SignedIn),
    ]),
    ("tokuly.geo.v1.TripService", &[
        ("StartTrip", Write, SignedIn),
        ("EndTrip", Write, SignedIn),
        ("GetTrip", Read, SignedIn),
        ("ListActiveTrips", Read, SignedIn),
        ("GetDirections", Read, SignedIn),
    ]),
    ("tokuly.geo.v1.SafetyService", &[
        ("CreatePlaceAlert", Write, SignedIn),
        ("RespondPlaceAlert", Write, SignedIn),
        ("ListPlaceAlerts", Read, SignedIn),
        ("DeletePlaceAlert", Write, SignedIn),
        ("TriggerSos", Session, SignedIn),
        ("ResolveSos", Session, SignedIn),
        ("GetActiveSos", Read, SignedIn),
    ]),
    ("tokuly.identity.v1.AuthService", &[
        ("SignUp", Session, Anyone),
        ("SignIn", Session, Anyone),
        ("RefreshToken", Session, Anyone),
        ("SignOut", Session, Anyone),
        ("CheckHandle", Session, Anyone),
        // Says only what the server supports; nothing about anyone.
        ("GetAuthCapabilities", Any, Anyone),
        ("BeginPasskeyRegistration", Session, SignedIn),
        ("FinishPasskeyRegistration", Session, SignedIn),
        ("BeginPasskeySignIn", Session, Anyone),
        ("FinishPasskeySignIn", Session, Anyone),
        ("RequestEmailVerification", Session, SignedIn),
        ("VerifyEmail", Session, Anyone),
        ("RequestPasswordReset", Session, Anyone),
        ("ResetPassword", Session, Anyone),
        ("StartDeviceLogin", Session, Anyone),
        ("PollDeviceLogin", Session, Anyone),
        ("GetDeviceLogin", Session, SignedIn),
        ("ApproveDeviceLogin", Session, SignedIn),
        // Holding and switching the accounts of a device is credential handling.
        ("ListDeviceAccounts", Session, Anyone),
        ("SwitchAccount", Session, Anyone),
        ("RemoveDeviceAccount", Session, Anyone),
        // Turns the caller's session into a web session: minting credentials.
        ("CreateWebHandoff", Session, SignedIn),
    ]),
    ("tokuly.identity.v1.AccountService", &[
        ("GetMe", Read, SignedIn),
        ("UpdateProfile", Write, SignedIn),
        ("SetStatus", Write, SignedIn),
        ("GetSettings", Read, SignedIn),
        ("UpdateSettings", Write, SignedIn),
        // Decides once and for good which protections for minors apply.
        ("SetBirthdate", Session, SignedIn),
        ("ChangePassword", Session, SignedIn),
        ("ChangeEmail", Session, SignedIn),
        ("ListSessions", Session, SignedIn),
        ("RevokeSession", Session, SignedIn),
        ("ListPasskeys", Session, SignedIn),
        ("DeletePasskey", Session, SignedIn),
        ("BeginTotpSetup", Session, SignedIn),
        ("EnableTotp", Session, SignedIn),
        ("DisableTotp", Session, SignedIn),
        ("ListSecurityEvents", Session, SignedIn),
        ("RequestAccountDeletion", Session, SignedIn),
        ("CancelAccountDeletion", Session, SignedIn),
        ("RequestDataExport", Session, SignedIn),
        ("ListConnections", Session, SignedIn),
        ("BeginConnection", Session, SignedIn),
        ("FinishConnection", Session, SignedIn),
        ("DeleteConnection", Session, SignedIn),
        ("UpdateProfileExtras", Write, SignedIn),
        ("PinSong", Write, SignedIn),
        ("RecheckProfileLinks", Write, SignedIn),
    ]),
    ("tokuly.identity.v1.ProfileService", &[
        ("GetProfile", With(&["identity:read", "geo:read"]), Anyone),
        ("BatchGetUsers", Read, Anyone),
        ("SearchUsers", Read, Anyone),
        ("RecordProfileView", Write, SignedIn),
        ("GetProfileViews", Read, SignedIn),
        ("ListProfilePrompts", Read, Anyone),
        ("SuggestProfileTags", Read, Anyone),
    ]),
    ("tokuly.media.v1.MediaService", &[
        ("CreateUpload", Write, SignedIn),
        ("GetUploadParts", Write, SignedIn),
        ("CompleteUpload", Write, SignedIn),
        ("AbortUpload", Write, SignedIn),
        ("GetAsset", Read, SignedIn),
        ("BatchGetAssets", Read, SignedIn),
        ("WatchAsset", Read, SignedIn),
        ("DeleteAsset", Write, SignedIn),
        ("GetLinkPreview", Read, SignedIn),
    ]),
    ("tokuly.notes.v1.NoteService", &[
        ("GetNoteRules", Read, Anyone),
        ("AgreeToNoteRules", Write, SignedIn),
        ("CreateNote", Write, SignedIn),
        ("DeleteNote", Write, SignedIn),
        ("SetNoteVisibility", Write, SignedIn),
        ("PinNote", Write, SignedIn),
        ("UnpinNote", Write, SignedIn),
        ("GetNote", Read, Anyone),
        ("BatchGetNotes", Read, Anyone),
        ("GetNoteThread", Read, Anyone),
        ("ListNoteQuotes", Read, Anyone),
        ("RecordNoteViews", Write, Anyone),
        ("LikeNote", Write, SignedIn),
        ("UnlikeNote", Write, SignedIn),
        ("RenoteNote", Write, SignedIn),
        ("UndoRenote", Write, SignedIn),
        ("ListNoteLikers", Read, Anyone),
        ("ListNoteRenoters", Read, Anyone),
        ("GetHomeTimeline", Read, SignedIn),
        ("GetFollowingTimeline", Read, SignedIn),
        ("GetGlobalTimeline", Read, Anyone),
        ("GetUserTimeline", Read, Anyone),
        ("GetHashtagTimeline", Read, Anyone),
        ("GetMentionsTimeline", Read, SignedIn),
        ("ListTrendingHashtags", Read, Anyone),
        ("SearchHashtags", Read, Anyone),
        ("ListTrendingNotes", Read, Anyone),
        ("EditNote", Write, SignedIn),
        ("ListNoteEdits", Read, Anyone),
        ("RedraftNote", Write, SignedIn),
        ("VotePoll", Write, SignedIn),
        ("GetNoteAnalytics", Read, SignedIn),
    ]),
    ("tokuly.notes.v1.NoteDraftService", &[
        ("SaveDraft", Write, SignedIn),
        ("GetDraft", Read, SignedIn),
        ("ListDrafts", Read, SignedIn),
        ("DeleteDraft", Write, SignedIn),
        ("PublishDraft", Write, SignedIn),
    ]),
    ("tokuly.notes.v1.NoteMuteService", &[
        ("GetMuteSettings", Read, SignedIn),
        ("UpdateMutedWords", Write, SignedIn),
        ("MuteThread", Write, SignedIn),
        ("UnmuteThread", Write, SignedIn),
        ("HideRenotesFrom", Write, SignedIn),
        ("ShowRenotesFrom", Write, SignedIn),
    ]),
    ("tokuly.notes.v1.NoteListService", &[
        ("CreateList", Write, SignedIn),
        ("UpdateList", Write, SignedIn),
        ("DeleteList", Write, SignedIn),
        ("GetList", Read, Anyone),
        ("ListLists", Read, Anyone),
        ("ListFollowedLists", Read, SignedIn),
        ("ListListsContainingMe", Read, SignedIn),
        ("AddListMembers", Write, SignedIn),
        ("RemoveListMembers", Write, SignedIn),
        ("ListListMembers", Read, Anyone),
        ("LeaveList", Write, SignedIn),
        ("FollowList", Write, SignedIn),
        ("UnfollowList", Write, SignedIn),
        ("GetListTimeline", Read, Anyone),
    ]),
    ("tokuly.notes.v1.AntennaService", &[
        ("CreateAntenna", Write, SignedIn),
        ("UpdateAntenna", Write, SignedIn),
        ("DeleteAntenna", Write, SignedIn),
        ("GetAntenna", Read, SignedIn),
        ("ListAntennas", Read, SignedIn),
        ("GetAntennaTimeline", Read, SignedIn),
    ]),
    ("tokuly.notes.v1.NoteChannelService", &[
        ("CreateChannel", Write, SignedIn),
        ("UpdateChannel", Write, SignedIn),
        ("ArchiveChannel", Write, SignedIn),
        ("GetChannel", Read, Anyone),
        ("ListChannels", Read, Anyone),
        ("FollowChannel", Write, SignedIn),
        ("UnfollowChannel", Write, SignedIn),
        ("AddChannelModerator", Write, SignedIn),
        ("RemoveChannelModerator", Write, SignedIn),
        ("ListChannelModerators", Read, Anyone),
        ("PinChannelNote", Write, SignedIn),
        ("UnpinChannelNote", Write, SignedIn),
        ("RemoveChannelNote", Write, SignedIn),
        ("GetChannelTimeline", Read, Anyone),
    ]),
    ("tokuly.notes.v1.ClipService", &[
        ("CreateClip", Write, SignedIn),
        ("UpdateClip", Write, SignedIn),
        ("DeleteClip", Write, SignedIn),
        ("GetClip", Read, Anyone),
        ("ListClips", Read, Anyone),
        ("AddNoteToClip", Write, SignedIn),
        ("RemoveNoteFromClip", Write, SignedIn),
        ("GetClipNotes", Read, Anyone),
        ("ListNoteClips", Read, Anyone),
    ]),
    ("tokuly.notes.v1.StoryService", &[
        ("CreateStory", Write, SignedIn),
        ("DeleteStory", Write, SignedIn),
        ("GetStory", Read, SignedIn),
        ("GetStoryTray", Read, SignedIn),
        ("ListUserStories", Read, SignedIn),
        ("MarkStoryViewed", Write, SignedIn),
        ("ListStoryViewers", Read, SignedIn),
        ("ReactToStory", Write, SignedIn),
        ("RemoveStoryReaction", Write, SignedIn),
        ("GetStoryCalendar", Read, SignedIn),
        ("ListArchivedStories", Read, SignedIn),
        ("CreateHighlight", Write, SignedIn),
        ("UpdateHighlight", Write, SignedIn),
        ("DeleteHighlight", Write, SignedIn),
        ("ReorderHighlights", Write, SignedIn),
        ("ListHighlights", Read, SignedIn),
        ("GetHighlight", Read, SignedIn),
    ]),
    ("tokuly.notify.v1.InboxService", &[
        ("ListNotifications", With(&["notify:read", "chat:read", "geo:read"]), SignedIn),
        ("GetUnreadCount", Read, SignedIn),
        ("MarkRead", Write, SignedIn),
        ("DeleteNotifications", Write, SignedIn),
        ("ClearNotifications", Write, SignedIn),
    ]),
    ("tokuly.notify.v1.PreferencesService", &[
        ("GetPreferences", Read, SignedIn),
        ("UpdatePreferences", Write, SignedIn),
        ("PausePush", Write, SignedIn),
        ("ResumePush", Write, SignedIn),
        ("MuteUser", Write, SignedIn),
        ("UnmuteUser", Write, SignedIn),
        ("ListMutedUsers", Read, SignedIn),
    ]),
    ("tokuly.notify.v1.PushService", &[
        ("GetPushConfig", Read, Anyone),
        ("RegisterDevice", Session, SignedIn),
        ("UnregisterDevice", Session, SignedIn),
        ("ListDevices", Session, SignedIn),
        ("SendTestPush", Write, SignedIn),
    ]),
    ("tokuly.realtime.v1.RealtimeService", &[
        ("GetEndpoints", Read, Anyone),
    ]),
    ("tokuly.school.v1.SchoolService", &[
        ("GetSchoolSettings", Read, SignedIn),
        ("UpdateSchoolSettings", Write, SignedIn),
    ]),
    ("tokuly.school.v1.TimetableService", &[
        ("ListLayoutPresets", Read, SignedIn),
        ("ListSubjects", Read, SignedIn),
        ("CreateSubject", Write, SignedIn),
        ("UpdateSubject", Write, SignedIn),
        ("DeleteSubject", Write, SignedIn),
        ("ListTerms", Read, SignedIn),
        ("GetTerm", Read, SignedIn),
        ("CreateTerm", Write, SignedIn),
        ("UpdateTerm", Write, SignedIn),
        ("DeleteTerm", Write, SignedIn),
        ("PutTimetableEntries", Write, SignedIn),
        ("DeleteTimetableEntries", Write, SignedIn),
        ("CreateTimetableChange", Write, SignedIn),
        ("DeleteTimetableChange", Write, SignedIn),
        ("CreateDayOverride", Write, SignedIn),
        ("DeleteDayOverride", Write, SignedIn),
        ("GetDay", Read, SignedIn),
        ("ListDays", Read, SignedIn),
        ("GetNow", Read, SignedIn),
        ("ListFriendTimetables", Read, SignedIn),
        ("GetFriendTimetable", Read, SignedIn),
        ("CopyFriendTimetable", Write, SignedIn),
        ("FindCommonFreePeriods", Read, SignedIn),
    ]),
    ("tokuly.school.v1.StudyService", &[
        ("StartStudySession", Write, SignedIn),
        ("PauseStudySession", Write, SignedIn),
        ("ResumeStudySession", Write, SignedIn),
        ("StopStudySession", Write, SignedIn),
        ("HeartbeatStudySession", Write, SignedIn),
        ("SkipStudyPhase", Write, SignedIn),
        ("GetCurrentStudySession", Read, SignedIn),
        ("LogStudySession", Write, SignedIn),
        ("UpdateStudySession", Write, SignedIn),
        ("DeleteStudySession", Write, SignedIn),
        ("ListStudySessions", Read, SignedIn),
        ("GetStudySummary", Read, SignedIn),
        ("GetStudyProgress", Read, SignedIn),
        ("GetStudyHeatmap", Read, SignedIn),
        ("ListStudyingFriends", Read, SignedIn),
        ("GetStudyRanking", Read, SignedIn),
        ("CheerStudy", Write, SignedIn),
        ("ListStudyCheers", Read, SignedIn),
    ]),
    ("tokuly.school.v1.StudyRoomService", &[
        ("CreateStudyRoom", Write, SignedIn),
        ("GetStudyRoom", Read, SignedIn),
        ("UpdateStudyRoom", Write, SignedIn),
        ("CloseStudyRoom", Write, SignedIn),
        ("ListStudyRooms", Read, SignedIn),
        ("JoinStudyRoom", Write, SignedIn),
        ("LeaveStudyRoom", Write, SignedIn),
        ("SetStudyRoomSubject", Write, SignedIn),
        ("ControlStudyRoomTimer", Write, SignedIn),
        ("SendStudyRoomReaction", Write, SignedIn),
        ("InviteToStudyRoom", Write, SignedIn),
        ("UninviteFromStudyRoom", Write, SignedIn),
        ("RemoveStudyRoomMember", Write, SignedIn),
    ]),
    ("tokuly.school.v1.ExamService", &[
        ("ListExams", Read, SignedIn),
        ("GetExam", Read, SignedIn),
        ("CreateExam", Write, SignedIn),
        ("UpdateExam", Write, SignedIn),
        ("DeleteExam", Write, SignedIn),
        ("PutExamSubject", Write, SignedIn),
        ("DeleteExamSubject", Write, SignedIn),
        ("SetExamResult", Write, SignedIn),
    ]),
    ("tokuly.school.v1.AssignmentService", &[
        ("ListAssignments", Read, SignedIn),
        ("CreateAssignment", Write, SignedIn),
        ("UpdateAssignment", Write, SignedIn),
        ("DeleteAssignment", Write, SignedIn),
    ]),
    ("tokuly.search.v1.SearchService", &[
        ("Search", Read, Anyone),
        ("Suggest", Read, Anyone),
        ("GetTrending", Read, Anyone),
        ("ListRecentSearches", Read, SignedIn),
        ("DeleteRecentSearch", Write, SignedIn),
        ("ClearRecentSearches", Write, SignedIn),
        ("SetHistoryPaused", Write, SignedIn),
    ]),
    ("tokuly.search.v1.SearchAdminService", &[
        ("GetIndexStats", Session, SignedIn),
        ("Reindex", Session, SignedIn),
        ("DeleteDocument", Session, SignedIn),
        ("ListBlockedTerms", Session, SignedIn),
        ("AddBlockedTerm", Session, SignedIn),
        ("RemoveBlockedTerm", Session, SignedIn),
        ("ListSynonymGroups", Session, SignedIn),
        ("SaveSynonymGroup", Session, SignedIn),
        ("DeleteSynonymGroup", Session, SignedIn),
    ]),
    ("tokuly.social.v1.FriendService", &[
        ("SendFriendRequest", Write, SignedIn),
        ("CancelFriendRequest", Write, SignedIn),
        ("RespondFriendRequest", Write, SignedIn),
        ("ListFriendRequests", Read, SignedIn),
        ("ListFriends", Read, SignedIn),
        ("RemoveFriend", Write, SignedIn),
        ("GetFriendship", Read, SignedIn),
        ("UpdateFriendPrefs", Write, SignedIn),
        ("ListBestFriends", Read, SignedIn),
        ("ListSuggestions", Read, SignedIn),
        ("DismissSuggestion", Write, SignedIn),
        ("MatchContacts", Write, SignedIn),
        ("BlockUser", Write, SignedIn),
        ("UnblockUser", Write, SignedIn),
        ("ListBlockedUsers", Read, SignedIn),
        ("GetMyInvite", Read, SignedIn),
        ("ResetMyInvite", Write, SignedIn),
        ("ResolveInvite", Read, Anyone),
        ("ListIntros", Read, SignedIn),
        ("DiscoverNearby", With(&["social:write", "geo:read"]), SignedIn),
    ]),
    ("tokuly.social.v1.InteractionService", &[
        ("Bump", With(&["social:write", "geo:write"]), SignedIn),
        ("ListBumps", With(&["social:read", "geo:read"]), SignedIn),
        ("Buzz", Write, SignedIn),
        ("Knock", Write, SignedIn),
        ("SendMapReaction", With(&["social:write", "geo:read"]), SignedIn),
        ("ListPendingMapReactions", With(&["social:read", "geo:read"]), SignedIn),
        ("AckMapReactions", Write, SignedIn),
        ("RecordMapView", With(&["social:write", "geo:read"]), SignedIn),
        ("GetMapViews", With(&["social:read", "geo:read"]), SignedIn),
    ]),
    ("tokuly.social.v1.FollowService", &[
        ("Follow", Write, SignedIn),
        ("Unfollow", Write, SignedIn),
        ("RemoveFollower", Write, SignedIn),
        ("ListFollowRequests", Read, SignedIn),
        ("RespondFollowRequest", Write, SignedIn),
        ("CancelFollowRequest", Write, SignedIn),
        ("ListFollows", Read, SignedIn),
        ("GetFollowSummary", Read, SignedIn),
        ("UpdateFollowPrefs", Write, SignedIn),
        ("GetFollowSettings", Read, SignedIn),
        ("UpdateFollowSettings", Write, SignedIn),
        ("ListFollowSuggestions", Read, SignedIn),
        ("DismissFollowSuggestion", Write, SignedIn),
    ]),
    ("tokuly.social.v1.CircleService", &[
        ("ListCircles", Read, SignedIn),
        ("GetCircle", Read, SignedIn),
        ("CreateCircle", Write, SignedIn),
        ("UpdateCircle", Write, SignedIn),
        ("DeleteCircle", Write, SignedIn),
        ("ReorderCircles", Write, SignedIn),
        ("AddCircleMembers", Write, SignedIn),
        ("RemoveCircleMembers", Write, SignedIn),
        ("ListCircleMembers", Read, SignedIn),
        ("ListCircleCandidates", Read, SignedIn),
    ]),
    ("tokuly.stamp.v1.StampStoreService", &[
        ("GetStoreHome", Read, Anyone),
        ("ListStorePacks", Read, Anyone),
        ("SearchPacks", Read, Anyone),
        ("ListPopularTags", Read, Anyone),
        ("ListCreatorPacks", Read, Anyone),
        ("GetPack", Read, Anyone),
        ("GetStamp", Read, Anyone),
    ]),
    ("tokuly.stamp.v1.StampLibraryService", &[
        ("GetLibrary", Read, SignedIn),
        ("ListInstalledPacks", Read, SignedIn),
        ("InstallPack", Write, SignedIn),
        ("UninstallPack", Write, SignedIn),
        ("ReorderInstalledPacks", Write, SignedIn),
        // Coins leave the account: spending takes the wallet scope, whatever is bought.
        ("PurchasePack", With(&["stamp:write", "wallet:write"]), SignedIn),
        ("ListPurchasedPacks", Read, SignedIn),
        ("ListFavoriteStamps", Read, SignedIn),
        ("FavoriteStamp", Write, SignedIn),
        ("UnfavoriteStamp", Write, SignedIn),
        ("ListRecentStamps", Read, SignedIn),
        ("ClearRecentStamps", Write, SignedIn),
        ("SaveStamp", Write, SignedIn),
        ("CreatePersonalStamp", Write, SignedIn),
        ("ListPersonalStamps", Read, SignedIn),
        ("UpdatePersonalStamp", Write, SignedIn),
        ("DeletePersonalStamp", Write, SignedIn),
        ("ReorderPersonalStamps", Write, SignedIn),
        ("SearchLibraryStamps", Read, SignedIn),
        ("ListUsageLog", Read, SignedIn),
    ]),
    ("tokuly.stamp.v1.StampStudioService", &[
        ("GetCreatorProfile", Read, SignedIn),
        ("ListMyPacks", Read, SignedIn),
        ("CreatePack", Write, SignedIn),
        ("UpdatePack", Write, SignedIn),
        ("DeletePack", Write, SignedIn),
        ("AddStamps", Write, SignedIn),
        ("UpdateStamp", Write, SignedIn),
        ("RemoveStamp", Write, SignedIn),
        ("ReorderStamps", Write, SignedIn),
        ("SubmitPack", Write, SignedIn),
        ("UnpublishPack", Write, SignedIn),
        ("GetPackStats", Read, SignedIn),
    ]),
    ("tokuly.stamp.v1.StampReviewService", &[
        ("ListReviewQueue", Session, SignedIn),
        ("ApprovePack", Session, SignedIn),
        ("RejectPack", Session, SignedIn),
        ("SetCreatorTrusted", Session, SignedIn),
        ("SetPackFeatured", Session, SignedIn),
    ]),
    ("tokuly.live.v1.LiveStreamService", &[
        ("CreateStream", Write, SignedIn),
        ("UpdateStream", Write, SignedIn),
        ("DeleteStream", Write, SignedIn),
        // The page without a playback token: tokens of restricted streams go to sessions only.
        ("GetStream", Read, Anyone),
        ("ListChannelStreams", Read, Anyone),
        ("ListLiveStreams", Read, Anyone),
        ("ListUpcomingStreams", Read, Anyone),
        ("ListSubscribedStreams", Read, SignedIn),
        // Which friends are on air, friends-only streams included.
        ("ListFriendStreams", With(&["live:read", "social:read"]), SignedIn),
        // The stream key and the ingest URLs that carry it.
        ("GetIngestInfo", Session, SignedIn),
        ("RotateStreamKey", Session, SignedIn),
        // Going on air.
        ("StartStream", Session, SignedIn),
        ("EndStream", Write, SignedIn),
        ("SetReminder", Write, SignedIn),
        // Puts the account into the audience; the answer carries no playback token.
        ("ReportWatching", Write, Anyone),
        // Who is watching.
        ("ListViewers", Read, SignedIn),
        // Ends the stream and sends its whole audience to someone else's.
        ("RaidStream", Session, SignedIn),
        // Whose raids the caller's channel takes.
        ("GetRaidSettings", Read, SignedIn),
        ("SetRaidSettings", Write, SignedIn),
    ]),
    ("tokuly.live.v1.LiveChatService", &[
        ("SendChatMessage", Write, SignedIn),
        ("ListChatMessages", Read, Anyone),
        ("ListChatReplay", Read, Anyone),
        ("DeleteChatMessage", Write, SignedIn),
        ("PinChatMessage", Write, SignedIn),
        ("UnpinChatMessage", Write, SignedIn),
        ("UpdateChatSettings", Write, SignedIn),
        ("GetBannedWords", Read, SignedIn),
        ("SetBannedWords", Write, SignedIn),
        ("RestrictChatUser", Write, SignedIn),
        ("UnrestrictChatUser", Write, SignedIn),
        ("ListChatRestrictions", Read, SignedIn),
        // Hands moderation power to another account, lastingly.
        ("AddModerator", Session, SignedIn),
        ("RemoveModerator", Session, SignedIn),
        ("ListModerators", Read, SignedIn),
    ]),
    ("tokuly.live.v1.LivePollService", &[
        ("CreatePoll", Write, SignedIn),
        ("VotePoll", Write, SignedIn),
        ("EndPoll", Write, SignedIn),
        ("ListPolls", Read, Anyone),
    ]),
    ("tokuly.live.v1.LiveGiftService", &[
        ("GetGiftTiers", Read, Anyone),
        // Spends coins.
        ("SendGift", With(&["live:write", "wallet:write"]), SignedIn),
        // What the account spent and earned, and who paid it.
        ("ListSentGifts", With(&["live:read", "wallet:read"]), SignedIn),
        ("ListReceivedGifts", With(&["live:read", "wallet:read"]), SignedIn),
        ("ListTopSupporters", Read, Anyone),
    ]),
    ("tokuly.live.v1.ClipService", &[
        ("CreateClip", Write, SignedIn),
        ("GetClip", Read, Anyone),
        ("UpdateClip", Write, SignedIn),
        ("DeleteClip", Write, SignedIn),
        ("ListClips", Read, Anyone),
    ]),
    ("tokuly.live.v1.OverlayService", &[
        ("ListOverlayPresets", Read, Anyone),
        // A widget's token is a secret (it opens the widget in OBS without a
        // sign-in), and these return it or replace it.
        ("ListOverlays", Session, SignedIn),
        ("CreateOverlay", Session, SignedIn),
        ("UpdateOverlay", Session, SignedIn),
        ("DeleteOverlay", Session, SignedIn),
        ("RotateOverlayToken", Session, SignedIn),
        // Opened with the widget's own token, which the request carries.
        ("GetOverlay", Read, Anyone),
        ("SendTestAlert", Write, SignedIn),
    ]),
    ("tokuly.live.v1.LiveAnalyticsService", &[
        ("GetRealtimeStats", Read, SignedIn),
        ("GetStreamAnalytics", Read, SignedIn),
        ("ListStreamReports", Read, SignedIn),
    ]),
    ("tokuly.video.v1.ChannelService", &[
        ("CreateChannel", Write, SignedIn),
        ("UpdateChannel", Write, SignedIn),
        ("DeleteChannel", Write, SignedIn),
        ("ListMyChannels", Read, SignedIn),
        ("SetDefaultChannel", Write, SignedIn),
        ("CheckChannelHandle", Read, Anyone),
        ("GetChannel", Read, Anyone),
        ("GetChannelPage", Read, Anyone),
        ("ListChannelVideos", Read, Anyone),
        ("Subscribe", Write, SignedIn),
        ("Unsubscribe", Write, SignedIn),
        ("ListSubscriptions", Read, SignedIn),
        ("ListSubscribers", Read, SignedIn),
        ("ListRecommendedChannels", Read, Anyone),
    ]),
    ("tokuly.video.v1.VideoService", &[
        ("CreateVideo", Write, SignedIn),
        ("UpdateVideo", Write, SignedIn),
        ("PublishVideo", Write, SignedIn),
        ("UnpublishVideo", Write, SignedIn),
        ("DeleteVideo", Write, SignedIn),
        ("GetVideo", Read, Anyone),
        ("BatchGetVideos", Read, Anyone),
        ("ListStudioVideos", Read, SignedIn),
        ("RateVideo", Write, SignedIn),
        ("SuggestGames", Read, Anyone),
        ("AddSubtitle", Write, SignedIn),
        ("UpdateSubtitle", Write, SignedIn),
        ("DeleteSubtitle", Write, SignedIn),
        ("ListSubtitles", Read, Anyone),
    ]),
    ("tokuly.video.v1.PlaybackService", &[
        ("StartPlayback", Write, Anyone),
        ("ReportPlayback", Write, Anyone),
        ("ListWatchHistory", Read, SignedIn),
        ("RemoveWatchHistoryItem", Write, SignedIn),
        ("ClearWatchHistory", Write, SignedIn),
        ("GetWatchHistorySettings", Read, SignedIn),
        ("SetWatchHistoryPaused", Write, SignedIn),
    ]),
    ("tokuly.video.v1.PlaylistService", &[
        ("CreatePlaylist", Write, SignedIn),
        ("UpdatePlaylist", Write, SignedIn),
        ("DeletePlaylist", Write, SignedIn),
        ("GetPlaylist", Read, Anyone),
        ("ListMyPlaylists", Read, SignedIn),
        ("ListChannelPlaylists", Read, Anyone),
        ("ListPlaylistItems", Read, Anyone),
        ("AddPlaylistItem", Write, SignedIn),
        ("RemovePlaylistItem", Write, SignedIn),
        ("MovePlaylistItem", Write, SignedIn),
    ]),
    ("tokuly.video.v1.VideoFeedService", &[
        ("GetHomeFeed", Read, Anyone),
        ("GetSubscriptionsFeed", Read, SignedIn),
        ("ListTrending", Read, Anyone),
        ("ListRelatedVideos", Read, Anyone),
        ("MarkNotInterested", Write, SignedIn),
        ("UndoNotInterested", Write, SignedIn),
    ]),
    ("tokuly.video.v1.WatchPartyService", &[
        ("CreateParty", Write, SignedIn),
        ("PreviewParty", Read, Anyone),
        ("JoinParty", Write, Anyone),
        ("GetParty", Read, Anyone),
        ("HeartbeatParty", Write, Anyone),
        ("LeaveParty", Write, Anyone),
        ("SetPartyPlayback", Write, SignedIn),
        ("SetPartyVideo", Write, SignedIn),
        ("SetPartyMemberRole", Write, SignedIn),
        ("RemovePartyMember", Write, SignedIn),
        ("UpdateParty", Write, SignedIn),
        ("SendPartyMessage", Write, Anyone),
        ("InviteToParty", Write, SignedIn),
        ("EndParty", Write, SignedIn),
    ]),
    ("tokuly.video.v1.StudioAnalyticsService", &[
        ("GetChannelAnalytics", Read, SignedIn),
        ("GetVideoAnalytics", Read, SignedIn),
        ("GetRealtimeAnalytics", Read, SignedIn),
    ]),
    ("tokuly.wallet.v1.WalletService", &[
        ("GetBalance", Read, SignedIn),
        ("ListLedgerEntries", Read, SignedIn),
        ("ListCoinPackages", Read, Anyone),
        ("StartPurchase", Session, SignedIn),
        ("ConfirmPurchase", Session, SignedIn),
        ("CancelPurchase", Session, SignedIn),
        ("GetPurchase", Read, SignedIn),
        ("ListPurchases", Read, SignedIn),
        ("GetDailyBonus", Read, SignedIn),
        ("ClaimDailyBonus", Write, SignedIn),
        ("GetSpendingLimit", Read, SignedIn),
        // A leaked token must not lift a protection the owner chose.
        ("SetSpendingLimit", Session, SignedIn),
    ]),
    ("tokuly.wallet.v1.EarningsService", &[
        ("GetEarningsSummary", Read, SignedIn),
        ("RequestPayout", Session, SignedIn),
        ("CancelPayoutRequest", Session, SignedIn),
        ("ListPayoutRequests", Read, SignedIn),
    ]),
    ("tokuly.wallet.v1.WalletAdminService", &[
        ("ListPayoutQueue", Session, SignedIn),
        ("GetPayoutRequest", Session, SignedIn),
        ("ApprovePayout", Session, SignedIn),
        ("RejectPayout", Session, SignedIn),
        ("MarkPayoutPaid", Session, SignedIn),
        ("GetUserWallet", Session, SignedIn),
        ("ListUserLedgerEntries", Session, SignedIn),
        ("AdjustBalance", Session, SignedIn),
        ("ListAdjustments", Session, SignedIn),
        ("ListAllCoinPackages", Session, SignedIn),
        ("SaveCoinPackage", Session, SignedIn),
    ]),
    ("tokuly.community.v1.CommunityService", &[
        ("CreateCommunity", Write, SignedIn),
        ("GetCommunity", Read, Anyone),
        ("UpdateCommunity", Write, SignedIn),
        ("DeleteCommunity", Write, SignedIn),
        ("CheckHandle", Read, Anyone),
        ("TransferOwnership", Write, SignedIn),
        ("ListMyCommunities", Read, SignedIn),
        ("ListUserCommunities", Read, Anyone),
        ("JoinCommunity", Write, SignedIn),
        ("PreviewInvite", Read, Anyone),
        ("LeaveCommunity", Write, SignedIn),
        ("CancelJoinRequest", Write, SignedIn),
        ("ListJoinRequests", Read, SignedIn),
        ("RespondJoinRequest", Write, SignedIn),
        ("ListMembers", Read, SignedIn),
        ("GetMember", Read, SignedIn),
        ("SetMemberRole", Write, SignedIn),
        ("UpdateMembership", Write, SignedIn),
        ("CreateInvite", Write, SignedIn),
        ("ListInvites", Read, SignedIn),
        ("RevokeInvite", Write, SignedIn),
    ]),
    ("tokuly.community.v1.CommunityBoardService", &[
        ("CreateChannel", Write, SignedIn),
        ("UpdateChannel", Write, SignedIn),
        ("DeleteChannel", Write, SignedIn),
        ("ReorderChannels", Write, SignedIn),
        ("ListChannels", Read, Anyone),
        ("CreateThread", Write, SignedIn),
        ("GetThread", Read, Anyone),
        ("UpdateThread", Write, SignedIn),
        ("DeleteThread", Write, SignedIn),
        ("ListThreads", Read, Anyone),
        ("ListAnnouncements", Read, Anyone),
        ("ListFollowedThreads", Read, SignedIn),
        ("PinThread", Write, SignedIn),
        ("LockThread", Write, SignedIn),
        ("SetAnnouncement", Write, SignedIn),
        ("SetThreadFollow", Write, SignedIn),
        ("MarkRead", Write, SignedIn),
        ("VotePoll", Write, SignedIn),
        ("ClosePoll", Write, SignedIn),
        ("CreateReply", Write, SignedIn),
        ("GetReply", Read, Anyone),
        ("UpdateReply", Write, SignedIn),
        ("DeleteReply", Write, SignedIn),
        ("ListReplies", Read, Anyone),
    ]),
    ("tokuly.community.v1.CommunityModerationService", &[
        ("RemoveMember", Write, SignedIn),
        ("BanMember", Write, SignedIn),
        ("UnbanMember", Write, SignedIn),
        ("ListBans", Read, SignedIn),
        ("TimeoutMember", Write, SignedIn),
        ("ClearTimeout", Write, SignedIn),
        ("GetSafetySettings", Read, SignedIn),
        ("UpdateSafetySettings", Write, SignedIn),
        ("SetSlowMode", Write, SignedIn),
        ("ListReviewQueue", Read, SignedIn),
        ("ReviewPost", Write, SignedIn),
        ("RevealAuthor", Session, SignedIn),
        ("GetContentHistory", Read, SignedIn),
        ("ListModerationLog", Read, SignedIn),
    ]),
    ("tokuly.community.v1.CommunityEventService", &[
        ("CreateEvent", Write, SignedIn),
        ("UpdateEvent", Write, SignedIn),
        ("CancelEvent", Write, SignedIn),
        ("DeleteEvent", Write, SignedIn),
        ("GetEvent", Read, Anyone),
        ("ListEvents", Read, Anyone),
        ("ListMyEvents", Read, SignedIn),
        ("Rsvp", Write, SignedIn),
        ("ListAttendees", Read, SignedIn),
        ("GetCheckInCode", Write, SignedIn),
        ("CheckIn", Write, SignedIn),
        ("CheckInAttendee", Write, SignedIn),
    ]),
    ("tokuly.community.v1.CommunityDiscoveryService", &[
        ("ListDirectory", Read, Anyone),
        ("ListTrending", Read, Anyone),
        ("ListFriendsCommunities", Read, SignedIn),
        ("ListSchoolCommunities", Read, SignedIn),
        ("ListPopularTags", Read, Anyone),
    ]),
    ("tokuly.plans.v1.FreeService", &[
        ("SetFreeStatus", Write, SignedIn),
        ("ClearFreeStatus", Write, SignedIn),
        ("GetFreeStatus", Read, SignedIn),
        ("ListFreeFriends", Read, SignedIn),
        ("AnswerFreeStatus", Write, SignedIn),
        ("ListFreeAnswers", Read, SignedIn),
        ("SetFreeAlert", Write, SignedIn),
        ("ListFreeAlerts", Read, SignedIn),
    ]),
    ("tokuly.plans.v1.PlanService", &[
        ("CreatePlan", Write, SignedIn),
        ("GetPlan", Read, SignedIn),
        ("UpdatePlan", Write, SignedIn),
        ("CancelPlan", Write, SignedIn),
        ("ListPlans", Read, SignedIn),
        ("InviteToPlan", Write, SignedIn),
        ("RemovePlanParticipant", Write, SignedIn),
        ("LeavePlan", Write, SignedIn),
        ("SetPlanRole", Write, SignedIn),
        ("RespondToPlan", Write, SignedIn),
        ("AddChecklistItem", Write, SignedIn),
        ("UpdateChecklistItem", Write, SignedIn),
        ("RemoveChecklistItem", Write, SignedIn),
        ("AddExpense", Write, SignedIn),
        ("UpdateExpense", Write, SignedIn),
        ("RemoveExpense", Write, SignedIn),
        ("ListExpenses", Read, SignedIn),
        ("GetSplit", Read, SignedIn),
        ("SettleTransfer", Write, SignedIn),
        ("RemoveSettlement", Write, SignedIn),
    ]),
    ("tokuly.plans.v1.PollService", &[
        ("CreatePoll", Write, SignedIn),
        ("GetPoll", Read, SignedIn),
        ("UpdatePoll", Write, SignedIn),
        ("ListPolls", Read, SignedIn),
        ("InviteToPoll", Write, SignedIn),
        ("AnswerPoll", Write, SignedIn),
        ("ClosePoll", Write, SignedIn),
        ("ReopenPoll", Write, SignedIn),
        ("FinalizePoll", Write, SignedIn),
        ("DeletePoll", Write, SignedIn),
        ("LeavePoll", Write, SignedIn),
        ("RemovePollParticipant", Write, SignedIn),
        ("RemindPollParticipants", Write, SignedIn),
    ]),
    ("tokuly.plans.v1.AnniversaryService", &[
        ("CreateCountdown", Write, SignedIn),
        ("UpdateCountdown", Write, SignedIn),
        ("DeleteCountdown", Write, SignedIn),
        ("GetCountdown", Read, SignedIn),
        ("ListCountdowns", Read, SignedIn),
        ("StartFriendshipCounter", Write, SignedIn),
        ("InviteCouple", Write, SignedIn),
        ("RespondCoupleInvite", Write, SignedIn),
        ("UpdateAnniversary", Write, SignedIn),
        ("EndAnniversary", Write, SignedIn),
        ("ListAnniversaries", Read, SignedIn),
        ("ListBirthdays", Read, SignedIn),
        ("GetPlansSettings", Read, SignedIn),
        ("UpdatePlansSettings", Write, SignedIn),
    ]),
    ("tokuly.plans.v1.CalendarService", &[
        ("GetCalendar", Read, SignedIn),
    ]),
    ("tokuly.quest.v1.QuestService", &[
        // Also hands over level-up coins that were earned but not paid yet;
        // nothing is decided here, so it stays a read.
        ("GetProgress", Read, SignedIn),
        ("ListXpHistory", Read, SignedIn),
        ("ListEarningRules", Read, Anyone),
        ("GetProfile", Read, Anyone),
        ("GetPreferences", Read, SignedIn),
        ("UpdatePreferences", Write, SignedIn),
    ]),
    ("tokuly.quest.v1.MissionService", &[
        // Draws today's missions and pays claims already made, if needed.
        ("ListMissions", Read, SignedIn),
        // Puts the reward's coins into the wallet.
        ("ClaimMission", With(&["quest:write", "wallet:write"]), SignedIn),
        ("RerollMission", Write, SignedIn),
    ]),
    ("tokuly.quest.v1.BadgeService", &[
        ("ListBadgeCatalog", Read, Anyone),
        ("GetBadge", Read, Anyone),
        ("ListUserBadges", Read, Anyone),
        ("SetShowcase", Write, SignedIn),
        ("SetTitle", Write, SignedIn),
    ]),
    ("tokuly.quest.v1.StreakService", &[
        ("ListStreaks", Read, SignedIn),
        ("GetStreak", Read, SignedIn),
        // Costs coins.
        ("RestoreStreak", With(&["quest:write", "wallet:write"]), SignedIn),
    ]),
    ("tokuly.quest.v1.LeaderboardService", &[
        ("ListLeaderboards", Read, SignedIn),
        ("GetLeaderboard", Read, SignedIn),
        ("GetSeason", Read, SignedIn),
        ("ListSeasonResults", Read, SignedIn),
    ]),
    ("tokuly.quest.v1.QuestAdminService", &[
        ("AwardBadge", Session, SignedIn),
        ("RevokeBadge", Session, SignedIn),
        ("ListBadgeActions", Session, SignedIn),
    ]),
    // Whatever returns audio credentials takes a session: they put a
    // listener (or a microphone) into a room of people, and that is a person
    // at a device, not a script. `spaces:read` shows who is in which room
    // right now and is offered as a sensitive scope.
    ("tokuly.spaces.v1.SpaceService", &[
        ("GetSpacesConfig", Read, Anyone),
        // Goes live at once with the caller inside, unless scheduled.
        ("CreateSpace", Session, SignedIn),
        ("UpdateSpace", Write, SignedIn),
        ("StartSpace", Session, SignedIn),
        ("CancelSpace", Write, SignedIn),
        ("EndSpace", Write, SignedIn),
        ("DeleteSpace", Write, SignedIn),
        ("GetSpace", Read, Anyone),
        ("JoinSpace", Session, SignedIn),
        ("LeaveSpace", Write, SignedIn),
        ("ListParticipants", Read, SignedIn),
        ("SetHandRaised", Write, SignedIn),
        ("InviteToStage", Write, SignedIn),
        // Makes the caller a speaker and returns credentials for it.
        ("RespondToStageInvite", Session, SignedIn),
        ("MoveToAudience", Write, SignedIn),
        ("SetCohost", Write, SignedIn),
        ("TransferHost", Write, SignedIn),
        ("MuteSpeaker", Write, SignedIn),
        ("RemoveParticipant", Write, SignedIn),
        ("UnbanUser", Write, SignedIn),
        ("ListBans", Read, SignedIn),
        ("SendReaction", Write, SignedIn),
        ("SetPin", Write, SignedIn),
        ("InviteToSpace", Write, SignedIn),
        ("RevokeSpaceInvite", Write, SignedIn),
        ("ListSpaceInvites", Read, SignedIn),
        ("SetReminder", Write, SignedIn),
        ("ListLiveSpaces", Read, Anyone),
        ("ListUpcomingSpaces", Read, Anyone),
        ("ListMySpaces", Read, SignedIn),
        ("ListPopularTags", Read, Anyone),
        // Which friends are in a room right now, across the friend list.
        ("ListFriendsInRooms", With(&["spaces:read", "social:read"]), SignedIn),
    ]),
    // A friend's moment carries where it was taken (shown by the ghost
    // rules of the map), so reading friends' moments takes the location
    // scope too; the caller's own day and calendar do not.
    ("tokuly.moments.v1.MomentService", &[
        ("GetToday", Read, SignedIn),
        ("PostMoment", Write, SignedIn),
        ("DeleteMoment", Write, SignedIn),
        ("GetMoment", With(&["moments:read", "geo:read"]), SignedIn),
        ("ListFriendMoments", With(&["moments:read", "geo:read"]), SignedIn),
        ("ListMapMoments", With(&["moments:read", "geo:read"]), SignedIn),
        ("GetCalendar", Read, SignedIn),
        ("GetMomentSettings", Read, SignedIn),
        ("UpdateMomentSettings", Write, SignedIn),
    ]),
    ("tokuly.moments.v1.MomentReactionService", &[
        ("React", Write, SignedIn),
        ("RemoveReaction", Write, SignedIn),
        ("ListReactions", Read, SignedIn),
        ("ListRealmojis", Read, SignedIn),
        ("SetRealmoji", Write, SignedIn),
        ("DeleteRealmoji", Write, SignedIn),
    ]),
    // Staff powers: wakes a whole region.
    ("tokuly.moments.v1.MomentAdminService", &[
        ("ListPromptRegions", Session, SignedIn),
        ("SendPromptNow", Session, SignedIn),
    ]),
    ("tokuly.spaces.v1.HangoutService", &[
        ("CreateHangout", Write, SignedIn),
        ("UpdateHangout", Write, SignedIn),
        ("DeleteHangout", Write, SignedIn),
        ("GetHangout", Read, SignedIn),
        ("ListHangouts", Read, SignedIn),
        ("InviteToHangout", Write, SignedIn),
        ("RespondToHangoutInvite", Write, SignedIn),
        ("RemoveHangoutMember", Write, SignedIn),
        ("QuitHangout", Write, SignedIn),
        ("TransferHangout", Write, SignedIn),
        ("SetHangoutMuted", Write, SignedIn),
        ("JoinHangout", Session, SignedIn),
        ("LeaveHangout", Write, SignedIn),
    ]),
    ("tokuly.shorts.v1.ShortService", &[
        ("CreateShort", Write, SignedIn),
        ("UpdateShort", Write, SignedIn),
        ("DeleteShort", Write, SignedIn),
        ("GetShort", Read, Anyone),
        ("BatchGetShorts", Read, Anyone),
        ("ListMyShorts", Read, SignedIn),
        ("PinShort", Write, SignedIn),
        ("UnpinShort", Write, SignedIn),
        ("SaveShort", Write, SignedIn),
        ("UnsaveShort", Write, SignedIn),
        ("ListSavedShorts", Read, SignedIn),
        ("ListLikedShorts", Read, SignedIn),
        // Counts a share.
        ("ShareShort", Write, Anyone),
        ("ListRemixes", Read, Anyone),
    ]),
    ("tokuly.shorts.v1.ShortFeedService", &[
        ("GetForYouFeed", Read, Anyone),
        ("GetFollowingFeed", Read, SignedIn),
        ("GetFriendsFeed", Read, SignedIn),
        // Counts views and marks shorts as seen.
        ("ReportPlayback", Write, Anyone),
        ("MarkNotInterested", Write, SignedIn),
        ("UndoNotInterested", Write, SignedIn),
    ]),
    ("tokuly.shorts.v1.ShortDiscoveryService", &[
        ("ListChannelShorts", Read, Anyone),
        ("ListUserShorts", Read, Anyone),
        ("GetHashtag", Read, Anyone),
        ("ListHashtagShorts", Read, Anyone),
        ("ListTrendingHashtags", Read, Anyone),
        ("SuggestHashtags", Read, Anyone),
        ("GetSound", Read, Anyone),
        ("ListSoundShorts", Read, Anyone),
        ("SuggestSounds", Read, Anyone),
    ]),
    // The handlers answer only for the caller's own shorts and channels.
    ("tokuly.shorts.v1.ShortAnalyticsService", &[
        ("GetShortAnalytics", Read, SignedIn),
        ("GetChannelShortsAnalytics", Read, SignedIn),
    ]),
];

#[cfg(test)]
mod tests {
    use super::*;

    fn scopes(path: &str) -> Vec<String> {
        match access_for(path) {
            Some(Access::Scopes(scopes)) => scopes,
            other => panic!("{path} takes scopes, got {other:?}"),
        }
    }

    #[test]
    fn rpcs_say_whether_a_caller_without_an_account_may_call_them() {
        assert_eq!(caller_for("/tokuly.identity.v1.AuthService/SignIn"), Some(Caller::Anyone));
        assert_eq!(caller_for("/tokuly.stamp.v1.StampStoreService/GetStoreHome"), Some(Caller::Anyone));
        assert_eq!(caller_for("tokuly.stamp.v1.StampStudioService/AddStamps"), Some(Caller::SignedIn));
        assert_eq!(caller_for("/tokuly.notify.v1.InboxService/MarkRead"), Some(Caller::SignedIn));
        assert_eq!(caller_for("/tokuly.unlisted.v1.NewService/NewMethod"), None);
    }

    #[test]
    fn listed_rpcs_need_the_scope_written_next_to_them() {
        assert_eq!(scopes("/tokuly.geo.v1.LocationService/ListFriendLocations"), ["geo:read"]);
        assert_eq!(scopes("tokuly.geo.v1.LocationService/ReportLocations"), ["geo:write"]);
        assert_eq!(scopes("/tokuly.notes.v1.NoteService/CreateNote"), ["notes:write"]);
        assert_eq!(scopes("/tokuly.identity.v1.AccountService/GetMe"), ["identity:read"]);
        assert_eq!(scopes("/tokuly.search.v1.SearchService/Suggest"), ["search:read"]);
        // Actions whose names sound like reading.
        assert_eq!(scopes("/tokuly.geo.v1.PlaceService/CheckIn"), ["geo:write"]);
        assert_eq!(scopes("/tokuly.media.v1.MediaService/GetUploadParts"), ["media:write"]);
        assert_eq!(scopes("/tokuly.chat.v1.ConversationService/MarkRead"), ["chat:write"]);
    }

    #[test]
    fn quest_spaces_and_shorts_follow_the_same_rules() {
        // Coins move only with the wallet scope.
        assert_eq!(scopes("/tokuly.quest.v1.MissionService/ClaimMission"), ["quest:write", "wallet:write"]);
        assert_eq!(scopes("/tokuly.quest.v1.StreakService/RestoreStreak"), ["quest:write", "wallet:write"]);
        assert_eq!(scopes("/tokuly.quest.v1.MissionService/RerollMission"), ["quest:write"]);
        // Staff.
        for method in ["AwardBadge", "RevokeBadge", "ListBadgeActions"] {
            let path = format!("/tokuly.quest.v1.QuestAdminService/{method}");
            assert_eq!(access_for(&path), Some(Access::SessionOnly), "{method}");
        }
        // Audio credentials are not for tokens.
        for path in [
            "/tokuly.spaces.v1.SpaceService/CreateSpace",
            "/tokuly.spaces.v1.SpaceService/StartSpace",
            "/tokuly.spaces.v1.SpaceService/JoinSpace",
            "/tokuly.spaces.v1.SpaceService/RespondToStageInvite",
            "/tokuly.spaces.v1.HangoutService/JoinHangout",
        ] {
            assert_eq!(access_for(path), Some(Access::SessionOnly), "{path}");
        }
        assert_eq!(scopes("/tokuly.spaces.v1.SpaceService/ListParticipants"), ["spaces:read"]);
        assert_eq!(scopes("/tokuly.spaces.v1.SpaceService/ListFriendsInRooms"), ["spaces:read", "social:read"]);
        assert_eq!(scopes("/tokuly.spaces.v1.SpaceService/RemoveParticipant"), ["spaces:write"]);
        assert_eq!(scopes("/tokuly.shorts.v1.ShortFeedService/ReportPlayback"), ["shorts:write"]);
        assert_eq!(scopes("/tokuly.shorts.v1.ShortDiscoveryService/SuggestSounds"), ["shorts:read"]);
        assert_eq!(scopes("/tokuly.shorts.v1.ShortAnalyticsService/GetShortAnalytics"), ["shorts:read"]);
    }

    #[test]
    fn live_streams_keep_their_keys_tokens_and_the_air_to_sessions() {
        // The stream key, going on air, sending the audience away, widget tokens, appointing moderators.
        for path in [
            "/tokuly.live.v1.LiveStreamService/GetIngestInfo",
            "/tokuly.live.v1.LiveStreamService/RotateStreamKey",
            "/tokuly.live.v1.LiveStreamService/StartStream",
            "/tokuly.live.v1.LiveStreamService/RaidStream",
            "/tokuly.live.v1.OverlayService/ListOverlays",
            "/tokuly.live.v1.OverlayService/CreateOverlay",
            "/tokuly.live.v1.OverlayService/UpdateOverlay",
            "/tokuly.live.v1.OverlayService/DeleteOverlay",
            "/tokuly.live.v1.OverlayService/RotateOverlayToken",
            "/tokuly.live.v1.LiveChatService/AddModerator",
            "/tokuly.live.v1.LiveChatService/RemoveModerator",
        ] {
            assert_eq!(access_for(path), Some(Access::SessionOnly), "{path}");
        }
        // Coins move only with the wallet scope, and what was paid is read with it.
        assert_eq!(scopes("/tokuly.live.v1.LiveGiftService/SendGift"), ["live:write", "wallet:write"]);
        assert_eq!(scopes("/tokuly.live.v1.LiveGiftService/ListSentGifts"), ["live:read", "wallet:read"]);
        assert_eq!(scopes("/tokuly.live.v1.LiveGiftService/ListReceivedGifts"), ["live:read", "wallet:read"]);
        assert_eq!(scopes("/tokuly.live.v1.LiveStreamService/ListFriendStreams"), ["live:read", "social:read"]);
        // The rest reads or writes the domain.
        assert_eq!(scopes("/tokuly.live.v1.LiveStreamService/GetStream"), ["live:read"]);
        assert_eq!(scopes("/tokuly.live.v1.LiveStreamService/ListViewers"), ["live:read"]);
        assert_eq!(scopes("/tokuly.live.v1.LiveStreamService/EndStream"), ["live:write"]);
        assert_eq!(scopes("/tokuly.live.v1.LiveChatService/RestrictChatUser"), ["live:write"]);
        assert_eq!(scopes("/tokuly.live.v1.OverlayService/GetOverlay"), ["live:read"]);
        // Whose raids a channel takes is the channel's own setting, read and written with the domain.
        assert_eq!(scopes("/tokuly.live.v1.LiveStreamService/GetRaidSettings"), ["live:read"]);
        assert_eq!(scopes("/tokuly.live.v1.LiveStreamService/SetRaidSettings"), ["live:write"]);
        let live = classified().filter(|(path, _)| path.starts_with("/tokuly.live.v1.")).count();
        assert_eq!(live, 59);
    }

    #[test]
    fn what_carries_location_or_messages_needs_those_scopes_too() {
        // Friends' coordinates, wherever the RPC lives.
        assert_eq!(scopes("/tokuly.feed.v1.MapStoryService/ListMapStories"), ["feed:read", "geo:read"]);
        assert_eq!(scopes("/tokuly.feed.v1.ActivityService/ListFriendsActivity"), ["feed:read", "geo:read"]);
        assert_eq!(scopes("/tokuly.identity.v1.ProfileService/GetProfile"), ["identity:read", "geo:read"]);
        assert_eq!(scopes("/tokuly.social.v1.FriendService/DiscoverNearby"), ["social:write", "geo:read"]);
        // The inbox holds message previews and place alerts.
        assert_eq!(
            scopes("/tokuly.notify.v1.InboxService/ListNotifications"),
            ["notify:read", "chat:read", "geo:read"]
        );
        // A report about a chat message quotes the message.
        assert_eq!(scopes("/tokuly.engagement.v1.ReportService/ListMyReports"), ["engagement:read", "chat:read"]);
        assert_eq!(scopes("/tokuly.moments.v1.MomentService/ListMapMoments"), ["moments:read", "geo:read"]);
        assert_eq!(scopes("/tokuly.moments.v1.MomentService/GetCalendar"), ["moments:read"]);
        // News is neither.
        assert_eq!(scopes("/tokuly.feed.v1.NewsService/ListNews"), ["feed:read"]);
    }

    #[test]
    fn credentials_money_out_emergencies_and_moderation_take_a_session() {
        for path in [
            "/tokuly.identity.v1.AuthService/SignIn",
            "/tokuly.identity.v1.AuthService/CheckHandle",
            "/tokuly.identity.v1.AccountService/ChangePassword",
            "/tokuly.identity.v1.AccountService/RequestAccountDeletion",
            "/tokuly.identity.v1.AccountService/RequestDataExport",
            "/tokuly.identity.v1.AccountService/BeginConnection",
            "/tokuly.identity.v1.AccountService/FinishConnection",
            "/tokuly.identity.v1.AccountService/DeleteConnection",
            "/tokuly.geo.v1.SafetyService/TriggerSos",
            "/tokuly.geo.v1.SafetyService/ResolveSos",
            "/tokuly.wallet.v1.EarningsService/RequestPayout",
            "/tokuly.wallet.v1.WalletService/StartPurchase",
            "/tokuly.wallet.v1.WalletService/SetSpendingLimit",
            "/tokuly.admin.v1.UserAdminService/SuspendUser",
            "/tokuly.admin.v1.AnnouncementService/ListAnnouncements",
            "/tokuly.wallet.v1.WalletAdminService/AdjustBalance",
            "/tokuly.search.v1.SearchAdminService/Reindex",
            "/tokuly.dev.v1.TokenService/CreateToken",
            "/tokuly.dev.v1.AppService/CreateApp",
            "/tokuly.dev.v1.WebhookService/CreateWebhook",
            "/tokuly.dev.v1.WebhookService/RotateWebhookSecret",
            "/tokuly.dev.v1.WebhookService/ReplayDelivery",
            "/tokuly.identity.v1.AccountService/ListConnections",
            "/tokuly.community.v1.CommunityModerationService/RevealAuthor",
        ] {
            assert_eq!(access_for(path), Some(Access::SessionOnly), "{path}");
        }
        assert_eq!(access_for("/tokuly.dev.v1.TokenService/GetCurrentToken"), Some(Access::AnyToken));
        assert_eq!(access_for("/tokuly.dev.v1.ReferenceService/ListServices"), Some(Access::AnyToken));
        assert_eq!(scopes("/tokuly.dev.v1.WebhookService/GetDelivery"), ["dev:read"]);
    }

    #[test]
    fn spending_coins_takes_the_wallet_scope_wherever_it_happens() {
        assert_eq!(scopes("/tokuly.stamp.v1.StampLibraryService/PurchasePack"), ["stamp:write", "wallet:write"]);
        assert_eq!(scopes("/tokuly.ask.v1.ComplimentService/BuyHint"), ["ask:write", "wallet:write"]);
        assert_eq!(scopes("/tokuly.wallet.v1.WalletService/ClaimDailyBonus"), ["wallet:write"]);
        // A round's own reward is not spending.
        assert_eq!(scopes("/tokuly.ask.v1.ComplimentService/Vote"), ["ask:write"]);
        // Splitting costs among friends moves no coins.
        assert_eq!(scopes("/tokuly.plans.v1.PlanService/SettleTransfer"), ["plans:write"]);
    }

    #[test]
    fn nothing_is_inferred_for_an_rpc_that_is_not_listed() {
        for path in [
            // Names that a prefix rule would have taken for reads.
            "/tokuly.notes.v1.NoteService/BatchDeleteNotes",
            "/tokuly.video.v1.PlaylistService/WatchLater",
            "/tokuly.wallet.v1.WalletService/CheckoutCart",
            // Services and versions that do not exist.
            "/tokuly.live.v1.LiveService/GetStreamKey",
            "/tokuly.notes.v1.NewService/GetThing",
            "/tokuly.notes.v2.NoteService/GetNote",
            // Not RPC paths at all.
            "/",
            "",
            "/healthz",
            "/oauth/token",
            "/tokuly.notes.v1.NoteService",
            "/tokuly.notes.v1.NoteService/",
            "/tokuly.notes.v1.NoteService/GetNote/more",
            "//tokuly.notes.v1.NoteService/GetNote",
            "/tokuly.notes.v1.NoteService/getnote",
        ] {
            assert_eq!(access_for(path), None, "{path:?}");
        }
    }

    #[test]
    fn the_table_lists_each_rpc_once_with_well_formed_scopes() {
        let mut paths: Vec<String> = classified().map(|(path, _)| path).collect();
        let listed = paths.len();
        assert_eq!(listed, TABLE.iter().map(|(_, methods)| methods.len()).sum::<usize>(), "every row resolves");
        paths.sort();
        paths.dedup();
        assert_eq!(paths.len(), listed, "no RPC is listed twice");
        for (path, access) in classified() {
            if let Access::Scopes(scopes) = access {
                assert!(
                    !scopes.is_empty() && scopes.iter().all(|scope| crate::api_tokens::is_scope(scope)),
                    "{path}: {scopes:?}"
                );
            }
        }
    }
}
