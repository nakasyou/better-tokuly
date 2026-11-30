//! What this domain needs from the notes domain, which it does not depend
//! on, both ways (the server bridges both, `crates/server/src/bridges.rs`):
//!
//! - [`PublicNotes`]: the notes everyone may see, to publish them
//!   (`tokuly_notes::listed`). Whatever the notes domain would not show
//!   someone who is not signed in, this domain never learns of.
//! - [`RemoteTimeline`]: posts from other servers, and the counts of what
//!   accounts elsewhere did to our notes, to hand them over to
//!   the following timelines of the people who follow their authors
//!   (`tokuly_notes::remote`). The notes domain writes its own tables, in
//!   the transaction this domain decides in.
use async_trait::async_trait;
use sqlx::PgConnection;
use tokuly_core::prelude::*;

use crate::html::Inline;

/// A note everyone may see.
#[derive(Debug, Clone, PartialEq)]
pub struct PublicNote {
    pub id: Uuid,
    pub author_id: Uuid,
    pub text: String,
    /// The content warning's line, when the note is folded behind one.
    pub content_warning: Option<String>,
    /// `ja`, `en`, or empty.
    pub language: String,
    /// The note it answers, when everyone may see that one too.
    pub reply_to_id: Option<Uuid>,
    pub created_at: Time,
    pub edited_at: Option<Time>,
}

#[async_trait]
pub trait PublicNotes: Send + Sync + 'static {
    /// The note, if everyone may see it now.
    async fn note(&self, note_id: Uuid) -> AppResult<Option<PublicNote>>;
    /// The author's notes everyone may see, newest first, older than `before`.
    async fn notes_by(&self, author_id: Uuid, before: Option<Uuid>, limit: i64) -> AppResult<Vec<PublicNote>>;
    /// How many there are.
    async fn count_by(&self, author_id: Uuid) -> AppResult<i64>;
}

/// Until the server connects the notes domain: no notes at all.
pub(crate) struct NoNotes;

#[async_trait]
impl PublicNotes for NoNotes {
    async fn note(&self, _: Uuid) -> AppResult<Option<PublicNote>> {
        Ok(None)
    }

    async fn notes_by(&self, _: Uuid, _: Option<Uuid>, _: i64) -> AppResult<Vec<PublicNote>> {
        Ok(Vec::new())
    }

    async fn count_by(&self, _: Uuid) -> AppResult<i64> {
        Ok(0)
    }
}

/// An account on another server, as posts from it are shown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteAuthor {
    pub actor_uri: String,
    /// `@name@host`.
    pub address: String,
    pub display_name: String,
    pub profile_url: String,
    /// Its avatar's address on its server; empty for none.
    pub avatar_url: String,
    /// The custom emoji its name uses.
    pub emojis: Vec<RemoteEmoji>,
}

/// A custom emoji of another server (`Emoji` in a `tag`): its shortcode
/// (without colons) and its picture's address there.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct RemoteEmoji {
    pub name: String,
    pub url: String,
}

/// A picture of a post from another server: its address there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteImage {
    pub url: String,
    /// Its description, plain.
    pub alt: String,
    pub width: u32,
    pub height: u32,
}

/// A public post from another server, its text sanitised ([`crate::html`]).
#[derive(Debug, Clone, PartialEq)]
pub struct RemotePost {
    pub author: RemoteAuthor,
    /// Its ActivityPub object ID.
    pub uri: String,
    /// The post on its own server.
    pub url: String,
    pub paragraphs: Vec<Vec<Inline>>,
    pub text: String,
    /// The content warning's line when it is folded behind one (may be empty).
    pub content_warning: Option<String>,
    pub language: String,
    /// It has videos or audio, or more pictures than are taken (linked, not shown).
    pub has_media: bool,
    /// Its pictures, at most [`crate::inbox::MAX_IMAGES`].
    pub images: Vec<RemoteImage>,
    pub published_at: Time,
    pub edited_at: Option<Time>,
}

/// Where posts from other servers go. Every method writes in `tx`.
#[async_trait]
pub trait RemoteTimeline: Send + Sync + 'static {
    /// `user_id` reads `author` from now on.
    async fn add_reader(&self, tx: &mut PgConnection, user_id: Uuid, author: &RemoteAuthor) -> AppResult<()>;
    /// `user_id` no longer reads the author of `actor_uri` (`None`: anyone).
    async fn remove_reader(&self, tx: &mut PgConnection, user_id: Uuid, actor_uri: Option<&str>) -> AppResult<()>;
    /// A new post (`edit` false) or a new version of one (`edit` true).
    /// Whether it was taken.
    async fn store(&self, tx: &mut PgConnection, post: &RemotePost, edit: bool) -> AppResult<bool>;
    /// The author deleted the post.
    async fn delete(&self, tx: &mut PgConnection, actor_uri: &str, uri: &str) -> AppResult<()>;
    /// The author is gone, with its posts.
    async fn forget_author(&self, tx: &mut PgConnection, actor_uri: &str) -> AppResult<()>;
    /// What accounts elsewhere did to a note of ours, counted here now.
    async fn set_counts(
        &self,
        tx: &mut PgConnection,
        note_id: Uuid,
        likes: i64,
        boosts: i64,
        replies: i64,
    ) -> AppResult<()>;
    /// Whether `text` holds one of `user_id`'s muted words.
    async fn mutes(&self, user_id: Uuid, text: &str) -> AppResult<bool>;
}

/// Until the server connects the notes domain: posts go nowhere.
pub(crate) struct NoTimeline;

#[async_trait]
impl RemoteTimeline for NoTimeline {
    async fn add_reader(&self, _: &mut PgConnection, _: Uuid, _: &RemoteAuthor) -> AppResult<()> {
        Ok(())
    }

    async fn remove_reader(&self, _: &mut PgConnection, _: Uuid, _: Option<&str>) -> AppResult<()> {
        Ok(())
    }

    async fn store(&self, _: &mut PgConnection, _: &RemotePost, _: bool) -> AppResult<bool> {
        Ok(false)
    }

    async fn delete(&self, _: &mut PgConnection, _: &str, _: &str) -> AppResult<()> {
        Ok(())
    }

    async fn forget_author(&self, _: &mut PgConnection, _: &str) -> AppResult<()> {
        Ok(())
    }

    async fn set_counts(&self, _: &mut PgConnection, _: Uuid, _: i64, _: i64, _: i64) -> AppResult<()> {
        Ok(())
    }

    async fn mutes(&self, _: Uuid, _: &str) -> AppResult<bool> {
        Ok(false)
    }
}
