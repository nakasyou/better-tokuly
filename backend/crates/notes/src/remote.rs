//! Posts from other servers: what the federation domain hands over, and
//! how they reach their readers' following timelines.
//!
//! The federation domain decides what is taken (signed by its author,
//! public, of an account someone here follows) and calls the functions
//! here, in its own transaction, through a bridge in the server. This
//! domain keeps its own copy of who reads whom (`note_remote_readers`) and
//! never takes a post of an author nobody reads; an author nobody reads
//! any more goes, with its posts. Posts are kept `remote_retention_days`
//! after they arrived. A reader who is a minor today sees none of them
//! (federation is for adults; the age is asked on every read).
//!
//! The text arrives sanitised into paragraphs of plain text and links
//! ([`RemoteInline`]) and is stored as the same [`RichText`] tree local
//! notes have, so clients render both alike. Pictures (up to 4) and the
//! author's avatar keep their addresses on the other server and reach
//! clients only through the media domain's image proxy
//! (`tokuly_media::link_preview::image_proxy`): fetched through the egress
//! guard, re-encoded, cached for a day — never hot-linked. A post is read-only here: no
//! likes, renotes, replies or quotes; it can be reported (SUBJECT_TYPE_NOTE,
//! see `subjects`) and taken down by a moderator.
use sqlx::PgConnection;
use tokuly_core::prelude::*;
use tokuly_media::link_preview::image_proxy::{self, Kind};
use tokuly_proto::{
    common::{Image, UserSummary, Visibility},
    notes::{
        Note, RemoteImage as ProtoRemoteImage, RemoteOrigin, RichText, TextBlock, TextEmoji, TextInline, TextLink,
        TextParagraph, text_block::Block, text_inline::Inline,
    },
};

use crate::{Notes, model::to_json, mutes::TimelineFilter, text};

/// Posts from other servers dropped per statement by the retention pass.
const PURGE_BATCH: i64 = 1000;

/// An account on another server, as the federation domain knows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteAuthor {
    /// Its ActivityPub actor.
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

/// A custom emoji of another server: its shortcode and its picture's
/// address there, shown only through the image proxy.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct RemoteEmoji {
    pub name: String,
    pub url: String,
}

impl RemoteEmoji {
    fn to_proto(&self, core: &Core) -> TextEmoji {
        TextEmoji { name: self.name.clone(), image: proxied(core, &self.url, Kind::Icon).into(), ..Default::default() }
    }
}

/// A picture of a post from another server: its address there, never shown
/// as it is ([`proxied`]).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct RemoteImage {
    pub url: String,
    /// Its description, plain.
    pub alt: String,
    pub width: u32,
    pub height: u32,
}

/// A picture of another server as clients get it: through the media
/// domain's image proxy (fetched through the egress guard, re-encoded,
/// cached), never from that server itself.
fn proxied(core: &Core, url: &str, kind: Kind) -> Option<Image> {
    (!url.is_empty()).then(|| Image { url: image_proxy::proxy_url(core, kind, url), ..Default::default() })
}

/// The stored text's custom emoji as clients get them: through the image
/// proxy (the text keeps their addresses on the other server).
fn proxied_emojis(core: &Core, mut body: RichText) -> RichText {
    for block in &mut body.blocks {
        let Some(Block::Paragraph(paragraph)) = &mut block.block else { continue };
        for inline in &mut paragraph.inlines {
            if let Some(Inline::Emoji(emoji)) = &mut inline.inline {
                let original = emoji.image.as_option().map(|image| image.url.clone()).unwrap_or_default();
                emoji.image = proxied(core, &original, Kind::Icon).into();
            }
        }
    }
    body
}

/// One piece of a paragraph: plain text, a custom emoji, or an `http(s)` link.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RemoteInline {
    /// Plain text; `\n` is a line break.
    Text(String),
    Link {
        url: String,
        label: String,
    },
    /// A custom emoji of the post's server: `:name:`, its picture at `url` there.
    Emoji {
        name: String,
        url: String,
    },
}

/// A post from another server, sanitised.
#[derive(Debug, Clone, PartialEq)]
pub struct RemotePost {
    pub author: RemoteAuthor,
    /// Its ActivityPub object ID.
    pub uri: String,
    /// The post on its own server.
    pub url: String,
    pub paragraphs: Vec<Vec<RemoteInline>>,
    /// The same text, plain (mutes, reports).
    pub text: String,
    /// The content warning's line when it is folded behind one (may be empty).
    pub content_warning: Option<String>,
    pub language: String,
    /// Videos or audio (or pictures beyond `images`), linked, not shown.
    pub has_media: bool,
    /// Its pictures, at most 4.
    pub images: Vec<RemoteImage>,
    pub published_at: Time,
    pub edited_at: Option<Time>,
}

/// The paragraphs as the text tree local notes have.
fn rich_text(paragraphs: &[Vec<RemoteInline>]) -> RichText {
    let inline = |piece: &RemoteInline| TextInline {
        inline: Some(match piece {
            RemoteInline::Text(text) => Inline::Text(text.clone()),
            RemoteInline::Link { url, label } => Inline::Link(Box::new(TextLink {
                url: url.clone(),
                label: if label.is_empty() || label == url {
                    Vec::new()
                } else {
                    vec![TextInline { inline: Some(Inline::Text(label.clone())), ..Default::default() }]
                },
                ..Default::default()
            })),
            // Stored with its address there; [`RemoteRow::to_note`] hands it out proxied.
            RemoteInline::Emoji { name, url } => Inline::Emoji(Box::new(TextEmoji {
                name: name.clone(),
                image: Image { url: url.clone(), ..Default::default() }.into(),
                ..Default::default()
            })),
        }),
        ..Default::default()
    };
    RichText {
        blocks: paragraphs
            .iter()
            .map(|paragraph| TextBlock {
                block: Some(Block::Paragraph(Box::new(TextParagraph {
                    inlines: paragraph.iter().map(inline).collect(),
                    ..Default::default()
                }))),
                ..Default::default()
            })
            .collect(),
        ..Default::default()
    }
}

/// The author's row, made or brought up to date.
async fn author_id(tx: &mut PgConnection, author: &RemoteAuthor) -> AppResult<Uuid> {
    Ok(sqlx::query_scalar(
        "INSERT INTO note_remote_authors (actor_uri, address, display_name, profile_url, avatar_url, emojis)
         VALUES ($1, $2, $3, $4, $5, $6)
         ON CONFLICT (actor_uri) DO UPDATE SET address = $2, display_name = $3, profile_url = $4, avatar_url = $5, emojis = $6
         RETURNING id",
    )
    .bind(&author.actor_uri)
    .bind(&author.address)
    .bind(&author.display_name)
    .bind(&author.profile_url)
    .bind(&author.avatar_url)
    .bind(to_json(&author.emojis)?)
    .fetch_one(&mut *tx)
    .await?)
}

/// `user_id` reads `author` from now on (their follow was accepted).
pub async fn add_reader(tx: &mut PgConnection, user_id: Uuid, author: &RemoteAuthor) -> AppResult<()> {
    let author_id = author_id(tx, author).await?;
    sqlx::query("INSERT INTO note_remote_readers (user_id, author_id) VALUES ($1, $2) ON CONFLICT DO NOTHING")
        .bind(user_id)
        .bind(author_id)
        .execute(&mut *tx)
        .await?;
    Ok(())
}

/// Authors nobody reads any more go, with their posts.
async fn drop_unread(tx: &mut PgConnection, author_ids: &[Uuid]) -> AppResult<()> {
    sqlx::query(
        "DELETE FROM note_remote_authors a WHERE a.id = ANY($1)
         AND NOT EXISTS (SELECT 1 FROM note_remote_readers r WHERE r.author_id = a.id)",
    )
    .bind(author_ids)
    .execute(&mut *tx)
    .await?;
    Ok(())
}

/// `user_id` no longer reads the author of `actor_uri` (`None`: anyone).
pub async fn remove_reader(tx: &mut PgConnection, user_id: Uuid, actor_uri: Option<&str>) -> AppResult<()> {
    let gone: Vec<Uuid> = sqlx::query_scalar(
        "DELETE FROM note_remote_readers r USING note_remote_authors a
         WHERE r.author_id = a.id AND r.user_id = $1 AND ($2::text IS NULL OR a.actor_uri = $2)
         RETURNING r.author_id",
    )
    .bind(user_id)
    .bind(actor_uri)
    .fetch_all(&mut *tx)
    .await?;
    drop_unread(tx, &gone).await
}

/// The author is gone on its server: so are its posts here, for everyone.
pub async fn forget_author(tx: &mut PgConnection, actor_uri: &str) -> AppResult<()> {
    sqlx::query("DELETE FROM note_remote_authors WHERE actor_uri = $1").bind(actor_uri).execute(&mut *tx).await?;
    Ok(())
}

/// Takes a new post (`edit` false) or a new version of one already taken
/// (`edit` true). Nothing happens when nobody reads its author, when an
/// edit names a post not taken, or when a moderator took it down. Whether
/// it was stored.
pub async fn store(tx: &mut PgConnection, post: &RemotePost, edit: bool) -> AppResult<bool> {
    let read: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM note_remote_readers r JOIN note_remote_authors a ON a.id = r.author_id
                        WHERE a.actor_uri = $1)",
    )
    .bind(&post.author.actor_uri)
    .fetch_one(&mut *tx)
    .await?;
    if !read {
        return Ok(false);
    }
    let author_id = author_id(tx, &post.author).await?;
    let body = to_json(&rich_text(&post.paragraphs))?;
    let (warned, warning) = match &post.content_warning {
        Some(line) => (true, line.as_str()),
        None => (false, ""),
    };
    // A post is its author's: an edit under another author's name changes nothing.
    let stored = if edit {
        sqlx::query(
            "UPDATE note_remote_notes SET url = $3, text = $4, body = $5, content_warning = $6, content_warning_text = $7,
                    language = $8, has_media = $9, edited_at = $10, images = $12
             WHERE uri = $1 AND author_id = $2 AND removed_at IS NULL",
        )
    } else {
        sqlx::query(
            "INSERT INTO note_remote_notes (uri, author_id, url, text, body, content_warning, content_warning_text,
                                            language, has_media, edited_at, published_at, images)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12)
             ON CONFLICT (author_id, uri) DO NOTHING",
        )
    }
    .bind(&post.uri)
    .bind(author_id)
    .bind(&post.url)
    .bind(&post.text)
    .bind(body)
    .bind(warned)
    .bind(warning)
    .bind(&post.language)
    .bind(post.has_media)
    .bind(post.edited_at)
    .bind(post.published_at)
    .bind(to_json(&post.images)?)
    .execute(&mut *tx)
    .await?;
    Ok(stored.rows_affected() > 0)
}

/// What accounts on other servers did to a note of ours, as the federation
/// domain counts it now (likes, boosts, replies); shown added to the note's
/// own counters. Setting the count (not adding to it) gives the same result
/// however often or late it comes.
pub async fn set_counts(tx: &mut PgConnection, note_id: Uuid, likes: i64, boosts: i64, replies: i64) -> AppResult<()> {
    sqlx::query(
        "UPDATE notes SET remote_like_count = $2, remote_renote_count = $3, remote_reply_count = $4 WHERE id = $1",
    )
    .bind(note_id)
    .bind(likes.max(0))
    .bind(boosts.max(0))
    .bind(replies.max(0))
    .execute(&mut *tx)
    .await?;
    Ok(())
}

/// Whether `text` holds one of `user_id`'s muted words (a reply or mention
/// from another server is not announced to them then).
pub async fn mutes_words(core: &Core, user_id: Uuid, text: &str) -> AppResult<bool> {
    let viewer = crate::visibility::Viewer::load(core, Some(user_id)).await?;
    Ok(TimelineFilter::load(core, &viewer).await?.mutes_text("", text))
}

/// The author deleted the post. Whether there was one.
pub async fn delete(tx: &mut PgConnection, actor_uri: &str, uri: &str) -> AppResult<bool> {
    let deleted = sqlx::query(
        "DELETE FROM note_remote_notes n USING note_remote_authors a
         WHERE n.author_id = a.id AND a.actor_uri = $1 AND n.uri = $2",
    )
    .bind(actor_uri)
    .bind(uri)
    .execute(&mut *tx)
    .await?;
    Ok(deleted.rows_affected() > 0)
}

/// A post as one timeline row.
#[derive(Debug, Clone, sqlx::FromRow)]
pub(crate) struct RemoteRow {
    pub id: Uuid,
    pub url: String,
    pub text: String,
    pub body: serde_json::Value,
    pub content_warning: bool,
    pub content_warning_text: String,
    pub language: String,
    pub has_media: bool,
    pub images: serde_json::Value,
    pub published_at: Time,
    pub edited_at: Option<Time>,
    pub actor_uri: String,
    pub address: String,
    pub display_name: String,
    pub avatar_url: String,
    pub emojis: serde_json::Value,
}

const REMOTE_COLUMNS: &str = "n.id, n.url, n.text, n.body, n.content_warning, n.content_warning_text, n.language, \
     n.has_media, n.images, n.published_at, n.edited_at, a.actor_uri, a.address, a.display_name, a.avatar_url, a.emojis";

impl RemoteRow {
    pub(crate) fn title(&self) -> String {
        let line = text::excerpt(&self.text, 60);
        if line.is_empty() { "ノート".to_owned() } else { line }
    }

    /// The post as a note for clients; its pictures and its author's
    /// avatar through the image proxy.
    pub(crate) fn to_note(&self, core: &Core) -> Note {
        let images: Vec<RemoteImage> = serde_json::from_value(self.images.clone()).unwrap_or_default();
        Note {
            id: self.id.to_string(),
            author: UserSummary {
                handle: self.address.trim_start_matches('@').to_owned(),
                display_name: self.display_name.clone(),
                avatar: proxied(core, &self.avatar_url, Kind::Icon).into(),
                ..Default::default()
            }
            .into(),
            text: self.text.clone(),
            body: proxied_emojis(core, serde_json::from_value::<RichText>(self.body.clone()).unwrap_or_default())
                .into(),
            visibility: Visibility::VISIBILITY_PUBLIC.into(),
            content_warning: self.content_warning,
            content_warning_text: self.content_warning_text.clone(),
            language: self.language.clone(),
            created_at: ts(self.published_at),
            edited_at: opt_ts(self.edited_at),
            remote: RemoteOrigin {
                actor_url: self.actor_uri.clone(),
                address: self.address.clone(),
                url: self.url.clone(),
                has_media: self.has_media,
                author_emojis: serde_json::from_value::<Vec<RemoteEmoji>>(self.emojis.clone())
                    .unwrap_or_default()
                    .iter()
                    .map(|emoji| emoji.to_proto(core))
                    .collect(),
                images: images
                    .iter()
                    .filter_map(|image| {
                        let mut shown = proxied(core, &image.url, Kind::Image)?;
                        shown.width = image.width as i32;
                        shown.height = image.height as i32;
                        Some(ProtoRemoteImage { image: shown.into(), alt: image.alt.clone(), ..Default::default() })
                    })
                    .collect(),
                ..Default::default()
            }
            .into(),
            ..Default::default()
        }
    }
}

impl Notes {
    /// The posts of the authors `user_id` reads, newest first: up to
    /// `limit` older than `before`. None for a reader who is a minor today.
    pub(crate) async fn remote_page(
        &self,
        user_id: Uuid,
        before: Option<Uuid>,
        limit: i64,
    ) -> AppResult<Vec<RemoteRow>> {
        if tokuly_identity::age::is_minor(&self.core, user_id).await? {
            return Ok(Vec::new());
        }
        let sql = format!(
            "SELECT {REMOTE_COLUMNS} FROM note_remote_notes n JOIN note_remote_authors a ON a.id = n.author_id
             WHERE n.author_id IN (SELECT author_id FROM note_remote_readers WHERE user_id = $1)
               AND n.removed_at IS NULL AND ($2::uuid IS NULL OR n.id < $2)
             ORDER BY n.id DESC LIMIT $3"
        );
        Ok(sqlx::query_as(sqlx::AssertSqlSafe(sql))
            .bind(user_id)
            .bind(before)
            .bind(limit)
            .fetch_all(&self.core.db)
            .await?)
    }

    /// A post `viewer` may see: one of an author they read, unless they are
    /// a minor today (`for_report`: any post that was not taken down — they
    /// are public on their server).
    pub(crate) async fn find_remote(
        &self,
        viewer: Option<Uuid>,
        id: Uuid,
        for_report: bool,
    ) -> AppResult<Option<RemoteRow>> {
        let Some(viewer) = viewer else { return Ok(None) };
        if !for_report && tokuly_identity::age::is_minor(&self.core, viewer).await? {
            return Ok(None);
        }
        let sql = format!(
            "SELECT {REMOTE_COLUMNS} FROM note_remote_notes n JOIN note_remote_authors a ON a.id = n.author_id
             WHERE n.id = $1 AND n.removed_at IS NULL
               AND ($3 OR EXISTS (SELECT 1 FROM note_remote_readers r WHERE r.author_id = n.author_id AND r.user_id = $2))"
        );
        Ok(sqlx::query_as(sqlx::AssertSqlSafe(sql))
            .bind(id)
            .bind(viewer)
            .bind(for_report)
            .fetch_optional(&self.core.db)
            .await?)
    }

    /// A moderator took the post down: it is hidden from everyone, its
    /// texts are emptied, and it is never taken again. Whether there was one.
    pub(crate) async fn remove_remote(&self, id: Uuid) -> AppResult<bool> {
        let removed = sqlx::query(
            "UPDATE note_remote_notes SET removed_at = now(), text = '', body = '{}', content_warning_text = ''
             WHERE id = $1 AND removed_at IS NULL",
        )
        .bind(id)
        .execute(&self.core.db)
        .await?;
        Ok(removed.rows_affected() > 0)
    }

    /// Drops the posts that arrived more than `remote_retention_days` ago,
    /// a batch at a time; how many. Taken-down posts stay (emptied) while
    /// their author does, so they are never taken again.
    pub async fn purge_remote(&self) -> AppResult<u64> {
        let mut purged = 0;
        loop {
            let done = sqlx::query(
                "DELETE FROM note_remote_notes WHERE id IN (
                     SELECT id FROM note_remote_notes
                     WHERE removed_at IS NULL AND created_at < now() - make_interval(days => $1::int)
                     LIMIT $2)",
            )
            .bind(self.cfg.remote_retention_days.min(i32::MAX as i64))
            .bind(PURGE_BATCH)
            .execute(&self.core.db)
            .await?
            .rows_affected();
            purged += done;
            if done < PURGE_BATCH as u64 {
                return Ok(purged);
            }
        }
    }

    /// `identity.user.deleted`: the account reads nobody elsewhere any more.
    pub(crate) async fn forget_remote_reader(&self, user_id: Uuid) -> AppResult<()> {
        let mut tx = self.core.db.begin().await?;
        remove_reader(&mut tx, user_id, None).await?;
        tx.commit().await?;
        Ok(())
    }
}

/// Keeps the posts the viewer's muted words do not hide.
pub(crate) fn unmuted(filter: &TimelineFilter, rows: Vec<RemoteRow>) -> Vec<RemoteRow> {
    rows.into_iter().filter(|row| !filter.mutes_text(&row.content_warning_text, &row.text)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paragraphs_become_the_text_tree() {
        let body = rich_text(&[
            vec![
                RemoteInline::Text("見て\n".into()),
                RemoteInline::Link { url: "https://a.example/".into(), label: "https://a.example/".into() },
            ],
            vec![RemoteInline::Link { url: "https://b.example/x".into(), label: "#tag".into() }],
        ]);
        assert_eq!(body.blocks.len(), 2);
        let Some(Block::Paragraph(first)) = &body.blocks[0].block else { panic!("a paragraph") };
        let Some(Inline::Link(bare)) = &first.inlines[1].inline else { panic!("a link") };
        // A label that is the URL itself is a bare link.
        assert!(bare.label.is_empty());
        let Some(Block::Paragraph(second)) = &body.blocks[1].block else { panic!("a paragraph") };
        let Some(Inline::Link(labelled)) = &second.inlines[0].inline else { panic!("a link") };
        assert_eq!(labelled.label.len(), 1);
    }
}
