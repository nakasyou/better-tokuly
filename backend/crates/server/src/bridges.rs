//! Glue between domains that must not depend on each other.
//!
//! A domain that needs something from a domain above it in the dependency
//! graph defines a small trait for it; the bridge here implements that trait
//! with the other domain's API. The server is the only crate that sees both
//! sides, so the domains stay independent.
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

use async_trait::async_trait;
use sqlx::PgConnection;
use tokuly_admin::{HiddenOwners, ReportEvidence, ReportedSubjects};
use tokuly_chat::{BotPlan, Chat, PersonalPlans};
use tokuly_community::Community;
use tokuly_core::{outbound::Localized, prelude::*, subject::SubjectInfo};
use tokuly_dev::{ConversationNotices, Friendships, ImageStore};
use tokuly_engagement::{ChannelDirectory, Engagement};
use tokuly_federation::{PublicNote, PublicNotes, RemoteAuthor, RemotePost, RemoteTimeline};
use tokuly_media::assets;
use tokuly_proto::{
    common::{ChannelSummary, StampRef, SubjectType},
    media::AssetPurpose,
};
use tokuly_quest::DirectChats;
use tokuly_shorts::{ClipDirectory, ClipMedia};
use tokuly_stamp::SendContext;
use tokuly_video::{PartyStamps, access::Viewer};

use crate::app::Domains;

/// Connects the domains to each other. Called once, after all of them exist.
pub fn connect(core: &Core, domains: &Domains) {
    domains.identity.add_profile_extension(Arc::new(AudienceForProfiles { core: core.clone() }));
    domains.video.set_party_stamps(Arc::new(StampsInParties { core: core.clone() }));
    domains.engagement.set_channel_directory(Arc::new(ChannelsForComments { core: core.clone() }));
    domains.quest.set_direct_chats(Arc::new(DirectChatsForStreaks { core: core.clone() }));
    domains.dev.set_images(Arc::new(ImagesForDevelopers { core: core.clone() }));
    domains.dev.set_conversation_notices(Arc::new(NoticesForBots { core: core.clone(), chat: domains.chat.clone() }));
    domains.dev.set_friendships(Arc::new(FriendsForMiniApps { core: core.clone() }));
    domains.admin.set_hidden_owners(Arc::new(AnonymousAuthors { community: domains.community.clone() }));
    domains.admin.set_report_evidence(Arc::new(EvidenceOfReports));
    domains.admin.set_reported_subjects(Arc::new(ReportedForModerators { engagement: domains.engagement.clone() }));
    domains.shorts.set_clip_directory(Arc::new(ClipsForShorts { core: core.clone() }));
    domains.federation.set_public_notes(Arc::new(NotesForFederation { notes: domains.notes.clone() }));
    domains.chat.set_personal_plans(Arc::new(PlansForTheBot { plans: domains.plans.clone() }));
    domains.federation.set_remote_timeline(Arc::new(PostsFromOtherServers { core: core.clone() }));
}

/// Publishing notes on other servers: federation asks, the notes domain
/// answers with what everyone may see (`tokuly_notes::listed`).
struct NotesForFederation {
    notes: tokuly_notes::Notes,
}

fn public_note(note: tokuly_notes::listed::ListedNote) -> PublicNote {
    PublicNote {
        id: note.id,
        author_id: note.author_id,
        text: note.text,
        content_warning: note.content_warning,
        language: note.language,
        reply_to_id: note.reply_to_id,
        created_at: note.created_at,
        edited_at: note.edited_at,
    }
}

#[async_trait]
impl PublicNotes for NotesForFederation {
    async fn note(&self, note_id: Uuid) -> AppResult<Option<PublicNote>> {
        Ok(self.notes.listed_note(note_id).await?.map(public_note))
    }

    async fn notes_by(&self, author_id: Uuid, before: Option<Uuid>, limit: i64) -> AppResult<Vec<PublicNote>> {
        Ok(self.notes.listed_notes_by(author_id, before, limit).await?.into_iter().map(public_note).collect())
    }

    async fn count_by(&self, author_id: Uuid) -> AppResult<i64> {
        self.notes.listed_note_count(author_id).await
    }
}

/// Posts from other servers: federation decides what is taken, the notes
/// domain keeps it for the following timelines (`tokuly_notes::remote`).
struct PostsFromOtherServers {
    core: Core,
}

fn remote_author(author: &RemoteAuthor) -> tokuly_notes::remote::RemoteAuthor {
    tokuly_notes::remote::RemoteAuthor {
        actor_uri: author.actor_uri.clone(),
        address: author.address.clone(),
        display_name: author.display_name.clone(),
        profile_url: author.profile_url.clone(),
        avatar_url: author.avatar_url.clone(),
        emojis: author
            .emojis
            .iter()
            .map(|emoji| tokuly_notes::remote::RemoteEmoji { name: emoji.name.clone(), url: emoji.url.clone() })
            .collect(),
    }
}

fn remote_post(post: &RemotePost) -> tokuly_notes::remote::RemotePost {
    use tokuly_federation::html::Inline;
    use tokuly_notes::remote::RemoteInline;
    tokuly_notes::remote::RemotePost {
        author: remote_author(&post.author),
        uri: post.uri.clone(),
        url: post.url.clone(),
        paragraphs: post
            .paragraphs
            .iter()
            .map(|paragraph| {
                paragraph
                    .iter()
                    .map(|piece| match piece {
                        Inline::Text(text) => RemoteInline::Text(text.clone()),
                        Inline::Link { url, label } => RemoteInline::Link { url: url.clone(), label: label.clone() },
                        Inline::Emoji { name, url } => RemoteInline::Emoji { name: name.clone(), url: url.clone() },
                    })
                    .collect()
            })
            .collect(),
        text: post.text.clone(),
        content_warning: post.content_warning.clone(),
        language: post.language.clone(),
        has_media: post.has_media,
        images: post
            .images
            .iter()
            .map(|image| tokuly_notes::remote::RemoteImage {
                url: image.url.clone(),
                alt: image.alt.clone(),
                width: image.width,
                height: image.height,
            })
            .collect(),
        published_at: post.published_at,
        edited_at: post.edited_at,
    }
}

#[async_trait]
impl RemoteTimeline for PostsFromOtherServers {
    async fn add_reader(&self, tx: &mut PgConnection, user_id: Uuid, author: &RemoteAuthor) -> AppResult<()> {
        tokuly_notes::remote::add_reader(tx, user_id, &remote_author(author)).await
    }

    async fn remove_reader(&self, tx: &mut PgConnection, user_id: Uuid, actor_uri: Option<&str>) -> AppResult<()> {
        tokuly_notes::remote::remove_reader(tx, user_id, actor_uri).await
    }

    async fn store(&self, tx: &mut PgConnection, post: &RemotePost, edit: bool) -> AppResult<bool> {
        tokuly_notes::remote::store(tx, &remote_post(post), edit).await
    }

    async fn delete(&self, tx: &mut PgConnection, actor_uri: &str, uri: &str) -> AppResult<()> {
        tokuly_notes::remote::delete(tx, actor_uri, uri).await.map(|_| ())
    }

    async fn forget_author(&self, tx: &mut PgConnection, actor_uri: &str) -> AppResult<()> {
        tokuly_notes::remote::forget_author(tx, actor_uri).await
    }

    async fn set_counts(
        &self,
        tx: &mut PgConnection,
        note_id: Uuid,
        likes: i64,
        boosts: i64,
        replies: i64,
    ) -> AppResult<()> {
        tokuly_notes::remote::set_counts(tx, note_id, likes, boosts, replies).await
    }

    async fn mutes(&self, user_id: Uuid, text: &str) -> AppResult<bool> {
        tokuly_notes::remote::mutes_words(&self.core, user_id, text).await
    }
}

/// Stamps in watch-party chat: the video domain asks, the stamp domain decides.
struct StampsInParties {
    core: Core,
}

#[async_trait]
impl PartyStamps for StampsInParties {
    async fn send_stamp(&self, user_id: Uuid, stamp_id: Uuid) -> AppResult<StampRef> {
        let stamp = tokuly_stamp::ensure_usable(&self.core, user_id, stamp_id).await?;
        // Party chat is live chat as far as usage statistics go.
        tokuly_stamp::record_send(&self.core, user_id, stamp_id, SendContext::LiveChat).await?;
        Ok(stamp)
    }
}

/// Commenting as a channel: engagement asks, the video domain owns channels.
struct ChannelsForComments {
    core: Core,
}

#[async_trait]
impl ChannelDirectory for ChannelsForComments {
    async fn owned_channel(&self, user_id: Uuid, channel_id: Uuid) -> AppResult<Option<ChannelSummary>> {
        let owned = tokuly_video::channels::owned_by(&self.core, user_id).await?;
        if !owned.iter().any(|channel| channel.id == channel_id) {
            return Ok(None);
        }
        Ok(self.summaries(&[channel_id]).await?.remove(&channel_id))
    }

    async fn summaries(&self, ids: &[Uuid]) -> AppResult<HashMap<Uuid, ChannelSummary>> {
        tokuly_video::channels::summaries(&self.core, ids).await
    }
}

/// Friend streaks: quest hears about a message with its conversation; chat
/// knows who the two people of a direct conversation are.
struct DirectChatsForStreaks {
    core: Core,
}

#[async_trait]
impl DirectChats for DirectChatsForStreaks {
    async fn members(&self, conversation_id: Uuid) -> AppResult<Option<(Uuid, Uuid)>> {
        tokuly_chat::direct_members(&self.core, conversation_id).await
    }
}

/// Application icons and bot avatars: the developer platform names an
/// upload, the media domain owns it.
struct ImagesForDevelopers {
    core: Core,
}

/// What an icon or a bot's avatar may have been uploaded as.
const DEVELOPER_IMAGE_PURPOSES: &[AssetPurpose] =
    &[AssetPurpose::ASSET_PURPOSE_AVATAR, AssetPurpose::ASSET_PURPOSE_CHANNEL_ICON];

#[async_trait]
impl ImageStore for ImagesForDevelopers {
    async fn image(&self, uploader: Uuid, asset_id: Uuid) -> AppResult<serde_json::Value> {
        assets::require_image_json(&self.core, asset_id, uploader, DEVELOPER_IMAGE_PURPOSES).await
    }

    async fn hold(&self, tx: &mut PgConnection, asset_id: Uuid, holder: &str) -> AppResult<()> {
        // A slot holds one image. Both steps run on the caller's
        // transaction, so setting the image the slot already has ends as it began.
        assets::detach_holder(&mut *tx, holder).await?;
        assets::attach(&mut *tx, asset_id, holder).await?;
        Ok(())
    }

    async fn release(&self, tx: &mut PgConnection, holder: &str) -> AppResult<()> {
        assets::detach_holder(&mut *tx, holder).await?;
        Ok(())
    }
}

/// Notices in a bot's conversations (it changed hands): the developer
/// platform asks, the chat domain posts them.
struct NoticesForBots {
    core: Core,
    chat: Chat,
}

#[async_trait]
impl ConversationNotices for NoticesForBots {
    async fn post_to_direct_conversations(&self, account: Uuid, key: &str, notice: Localized) -> AppResult<()> {
        // Queued in batches (chat's job posts them): the event consumer that
        // asks is not held up by a bot with thousands of conversations.
        let conversations = tokuly_chat::direct_conversations_of(&self.core, account).await?;
        self.chat.queue_notices(&conversations, key, &notice).await
    }
}

/// The friends a person hands to a mini app: the developer platform asks,
/// the social domain knows.
struct FriendsForMiniApps {
    core: Core,
}

#[async_trait]
impl Friendships for FriendsForMiniApps {
    async fn friends_among(&self, user_id: Uuid, candidates: &[Uuid]) -> AppResult<HashSet<Uuid>> {
        let friends: HashSet<Uuid> = tokuly_social::graph::friend_ids(&self.core, user_id).await?.into_iter().collect();
        Ok(candidates.iter().copied().filter(|id| friends.contains(id)).collect())
    }
}

/// Reports about posts in anonymous channels arrive without an owner: the
/// admin domain asks, the community domain knows who wrote them, and who
/// else is involved and must therefore not be told. Only the moderation
/// queue gets the answer.
struct AnonymousAuthors {
    community: Community,
}

#[async_trait]
impl HiddenOwners for AnonymousAuthors {
    async fn owner_for_moderation(&self, subject_type: SubjectType, subject_id: Uuid) -> AppResult<Option<Uuid>> {
        self.community.author_for_moderation(subject_type, subject_id).await
    }

    async fn is_party(&self, subject_type: SubjectType, subject_id: Uuid, user_id: Uuid) -> AppResult<bool> {
        self.community.is_party_for_moderation(subject_type, subject_id, user_id).await
    }
}

/// Uploads of reported content: the admin domain holds them for a case, the
/// domain that keeps the content knows which they are, media keeps them.
/// Chat messages are the content whose uploads the sender can take back
/// (unsend); other domains keep theirs until they delete the content.
struct EvidenceOfReports;

#[async_trait]
impl ReportEvidence for EvidenceOfReports {
    async fn hold(
        &self,
        conn: &mut PgConnection,
        subject_type: SubjectType,
        subject_id: Uuid,
        holder: &str,
    ) -> AppResult<()> {
        if subject_type == SubjectType::SUBJECT_TYPE_CHAT_MESSAGE {
            tokuly_chat::hold_message_media(conn, subject_id, holder).await?;
        }
        Ok(())
    }

    async fn release(&self, conn: &mut PgConnection, holder: &str) -> AppResult<()> {
        assets::detach_holder(conn, holder).await?;
        Ok(())
    }
}

/// Making a short from a clip: shorts asks, the live domain owns clips.
struct ClipsForShorts {
    core: Core,
}

#[async_trait]
impl ClipDirectory for ClipsForShorts {
    async fn clip_of(&self, user_id: Uuid, clip_id: &str) -> AppResult<Option<ClipMedia>> {
        let Some(clip) = tokuly_live::clips::find_ref(&self.core, clip_id).await? else { return Ok(None) };
        let (true, Some(asset_id)) = (clip.is_ready() && clip.creator_id == user_id, clip.asset_id) else {
            return Ok(None);
        };
        // A short has an audience of its own. Whoever cut a clip from someone
        // else's stream or video may post it only while everyone may watch
        // that source: a clip of a friends-only stream must not leave its
        // audience this way.
        if clip.owner_id != user_id {
            let viewer = Viewer { user_id: Some(user_id), ..Default::default() };
            let source = tokuly_live::clips::source_of(&self.core, &viewer, &clip).await?;
            if !source.is_some_and(|source| source.public) {
                return Ok(None);
            }
        }
        Ok(Some(ClipMedia { clip_id: clip.id, asset_id }))
    }
}

/// Reported content in the case view: admin asks, engagement keeps the
/// reports and asks the owning domain as each reporter.
struct ReportedForModerators {
    engagement: Engagement,
}

#[async_trait]
impl ReportedSubjects for ReportedForModerators {
    async fn reported_subject(
        &self,
        staff_id: Uuid,
        subject_type: SubjectType,
        subject_id: Uuid,
    ) -> AppResult<Option<SubjectInfo>> {
        self.engagement.resolve_reported_subject(staff_id, subject_type, subject_id).await
    }
}

/// The social domain's audiences (followers, locked accounts, close
/// friends, circles) for the プロフ帳 of identity, which cannot depend on
/// the social domain.
struct AudienceForProfiles {
    core: Core,
}

#[async_trait]
impl tokuly_identity::ProfileExtension for AudienceForProfiles {
    async fn audience_tie(
        &self,
        viewer: Option<Uuid>,
        owner: Uuid,
        circles: &[Uuid],
    ) -> AppResult<Option<tokuly_identity::extras::AudienceTie>> {
        use tokuly_identity::extras::{AudienceTie, Tier};
        use tokuly_social::graph;
        let owner_locked = graph::locked_among(&self.core, &[owner]).await?.contains(&owner);
        let Some(viewer) = viewer else {
            return Ok(Some(AudienceTie { owner_locked, ..Default::default() }));
        };
        let tier = if graph::are_friends(&self.core, owner, viewer).await? {
            Tier::Friend
        } else if graph::follows(&self.core, viewer, owner).await? {
            Tier::Follower
        } else {
            Tier::Other
        };
        let close_friend = graph::is_close_friend(&self.core, owner, viewer).await?;
        let mut member_of = Vec::new();
        for circle in circles {
            if graph::may_see(&self.core, owner, Some(viewer), graph::ContentAudience::Circle(*circle)).await? {
                member_of.push(*circle);
            }
        }
        Ok(Some(AudienceTie { tier, owner_locked, close_friend, circles: member_of }))
    }

    async fn locked_among(&self, owners: &[Uuid]) -> AppResult<std::collections::HashSet<Uuid>> {
        tokuly_social::graph::locked_among(&self.core, owners).await
    }
}

/// A person's plans for Tokuly Bot, once they let it look (`BOT_TOOL_PLANS`):
/// the chat domain asks, the plans domain answers with what an assistant may
/// be told.
struct PlansForTheBot {
    plans: tokuly_plans::Plans,
}

#[async_trait]
impl PersonalPlans for PlansForTheBot {
    async fn plans_for_assistant(&self, user_id: Uuid) -> AppResult<Vec<BotPlan>> {
        use tokuly_plans::PlanAnswer;
        let plans = self.plans.plans_for_assistant(user_id).await?;
        Ok(plans
            .into_iter()
            .map(|plan| BotPlan {
                title: plan.title,
                emoji: plan.emoji,
                when: plan.when.describe(),
                place: plan.place_name,
                address: plan.place_address,
                my_answer: match plan.answer {
                    PlanAnswer::Invited => "invited",
                    PlanAnswer::Going => "going",
                    PlanAnswer::Maybe => "maybe",
                    PlanAnswer::Waitlisted => "waitlisted",
                },
                hosting: plan.hosting,
                title_authors: plan.title_authors,
                place_authors: plan.place_authors,
                title_withheld: false,
                place_withheld: false,
            })
            .collect())
    }
}
