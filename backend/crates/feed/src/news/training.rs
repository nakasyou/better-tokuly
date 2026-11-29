//! Readers' consent to train the news recommender on their clicks (#889),
//! and the export of what they opened for training (#845).
//!
//! The consent is off until the reader turns it on, and never available to
//! minors (by age today). Turning it off deletes it: every export made
//! afterwards leaves the reader out, and turning it on again counts only the
//! clicks from then on.
//!
//! The export (`tokuly news-training-export`) writes the shape of
//! Informfully's IDEA dataset, which `tools/news-recommender` trains on:
//!
//! - `interactions.json`: `[{informfully_id, articleId, createdAt}]`, one per
//!   reader and article, on the day (UTC) of the reader's last click: the
//!   exact moment would let anyone holding the clicks, or another export,
//!   find the reader again by a few (article, time) pairs;
//! - `articles.json`: `[{articleId, outlet, primaryCategory, subCategories,
//!   datePublished}]` for the articles clicked: the source's name, the tags
//!   and the date. No titles, summaries or links.
//!
//! Only readers who said yes and are adults on the day of the export are in
//! it, and only their clicks since they said yes. A reader's `informfully_id`
//! is made for that export alone and kept nowhere, so two exports cannot be
//! joined on a person and nothing in one names an account.
use std::{
    collections::{HashMap, HashSet},
    fs::{DirBuilder, OpenOptions},
    io::{BufWriter, Write as _},
    os::unix::fs::{DirBuilderExt as _, OpenOptionsExt as _},
    path::Path,
};

use serde::Serialize;
use tokuly_core::prelude::*;
use tokuly_proto::feed::NewsTrainingConsent;

use crate::Feed;

/// How far back an export reaches unless asked otherwise.
pub const DEFAULT_EXPORT_DAYS: u32 = 180;

/// One line of `interactions.json`.
#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct Interaction {
    pub informfully_id: String,
    #[serde(rename = "articleId")]
    pub article_id: Uuid,
    #[serde(rename = "createdAt")]
    pub created_at: Time,
}

/// One line of `articles.json`.
#[derive(Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct TrainingArticle {
    pub article_id: Uuid,
    /// The source's name.
    pub outlet: String,
    /// The first tag; empty when the article has none.
    pub primary_category: String,
    /// The other tags.
    pub sub_categories: Vec<String>,
    pub date_published: Time,
}

/// What one export holds.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct TrainingSet {
    pub interactions: Vec<Interaction>,
    pub articles: Vec<TrainingArticle>,
    /// Readers in it.
    pub readers: usize,
}

#[derive(sqlx::FromRow)]
struct ClickRow {
    user_id: Uuid,
    article_id: Uuid,
    last_clicked_at: Time,
}

#[derive(sqlx::FromRow)]
struct ArticleRow {
    id: Uuid,
    outlet: String,
    tags: Vec<String>,
    published_at: Time,
}

impl Feed {
    /// The reader's consent as they see it.
    pub(crate) async fn training_consent(&self, user_id: Uuid) -> AppResult<NewsTrainingConsent> {
        if tokuly_identity::age::is_minor(&self.core, user_id).await? {
            return Ok(NewsTrainingConsent { enabled: false, available: false, ..Default::default() });
        }
        let enabled: bool =
            sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM news_training_opt_ins WHERE user_id = $1)")
                .bind(user_id)
                .fetch_one(&self.core.db)
                .await?;
        Ok(NewsTrainingConsent { enabled, available: true, ..Default::default() })
    }

    /// Turns the consent on or off. On while it is on keeps the moment it
    /// was turned on (the clicks since were allowed all along).
    pub(crate) async fn set_training_consent(&self, user_id: Uuid, enabled: bool) -> AppResult<NewsTrainingConsent> {
        if enabled {
            let minor = tokuly_identity::age::is_minor(&self.core, user_id).await?;
            ensure!(
                !minor,
                precondition,
                "NEWS_TRAINING_MINORS",
                "only people 18 and over can help train recommendations"
            );
            sqlx::query("INSERT INTO news_training_opt_ins (user_id) VALUES ($1) ON CONFLICT (user_id) DO NOTHING")
                .bind(user_id)
                .execute(&self.core.db)
                .await?;
        } else {
            sqlx::query("DELETE FROM news_training_opt_ins WHERE user_id = $1")
                .bind(user_id)
                .execute(&self.core.db)
                .await?;
        }
        self.training_consent(user_id).await
    }

    /// What may be exported today: the clicks of the last `days` days by
    /// readers who said yes (since they did) and are adults today.
    pub async fn news_training_set(&self, days: u32) -> AppResult<TrainingSet> {
        // Bots, banned accounts and accounts on their way out are no readers.
        let opted_in: Vec<Uuid> = sqlx::query_scalar(
            "SELECT o.user_id FROM news_training_opt_ins o JOIN users u ON u.id = o.user_id
             WHERE NOT u.bot AND u.banned_at IS NULL AND u.deletion_scheduled_at IS NULL AND u.deleted_at IS NULL",
        )
        .fetch_all(&self.core.db)
        .await?;
        let minors = tokuly_identity::age::minors_among(&self.core, &opted_in).await?;
        let readers: Vec<Uuid> = opted_in.into_iter().filter(|id| !minors.contains(id)).collect();

        let clicks: Vec<ClickRow> = sqlx::query_as(
            "SELECT c.user_id, c.article_id, date_trunc('day', c.last_clicked_at, 'UTC') AS last_clicked_at
             FROM news_clicks c
             JOIN news_training_opt_ins o ON o.user_id = c.user_id
             JOIN news_articles n ON n.id = c.article_id
             WHERE c.user_id = ANY($1) AND c.last_clicked_at >= o.opted_in_at
               AND c.last_clicked_at >= now() - make_interval(days => $2) AND n.removed_at IS NULL",
        )
        .bind(&readers)
        .bind(i32::try_from(days).unwrap_or(i32::MAX))
        .fetch_all(&self.core.db)
        .await?;

        // A fresh random name per reader; the order of the rows tells nothing
        // about the accounts behind them either.
        let mut names: HashMap<Uuid, String> = HashMap::new();
        let mut interactions: Vec<Interaction> = clicks
            .into_iter()
            .map(|click| Interaction {
                informfully_id: names.entry(click.user_id).or_insert_with(|| Uuid::new_v4().to_string()).clone(),
                article_id: click.article_id,
                created_at: click.last_clicked_at,
            })
            .collect();
        interactions.sort_by(|a, b| {
            (&a.informfully_id, a.created_at, a.article_id).cmp(&(&b.informfully_id, b.created_at, b.article_id))
        });

        let clicked: Vec<Uuid> =
            interactions.iter().map(|i| i.article_id).collect::<HashSet<_>>().into_iter().collect();
        let rows: Vec<ArticleRow> = sqlx::query_as(
            "SELECT n.id, s.name AS outlet, n.tags, n.published_at
             FROM news_articles n JOIN news_sources s ON s.id = n.source_id
             WHERE n.id = ANY($1) ORDER BY n.id",
        )
        .bind(&clicked)
        .fetch_all(&self.core.db)
        .await?;
        let articles = rows
            .into_iter()
            .map(|row| {
                let mut tags = row.tags.into_iter();
                TrainingArticle {
                    article_id: row.id,
                    outlet: row.outlet,
                    primary_category: tags.next().unwrap_or_default(),
                    sub_categories: tags.collect(),
                    date_published: row.published_at,
                }
            })
            .collect();
        Ok(TrainingSet { interactions, articles, readers: names.len() })
    }

    /// Writes [`Self::news_training_set`] to a new directory `dir` (refused
    /// when it exists), readable by its owner alone.
    pub async fn export_news_training(&self, dir: &Path, days: u32) -> anyhow::Result<TrainingSet> {
        let set = self.news_training_set(days).await.map_err(|e| anyhow::anyhow!("reading the clicks: {e}"))?;
        DirBuilder::new().mode(0o700).create(dir)?;
        write_json(&dir.join("articles.json"), &set.articles)?;
        write_json(&dir.join("interactions.json"), &set.interactions)?;
        Ok(set)
    }
}

fn write_json(path: &Path, value: &impl Serialize) -> anyhow::Result<()> {
    let file = OpenOptions::new().write(true).create_new(true).mode(0o600).open(path)?;
    let mut writer = BufWriter::new(file);
    serde_json::to_writer(&mut writer, value)?;
    writer.flush()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_have_the_idea_dataset_names() {
        let article_id = Uuid::nil();
        let at: Time = "2026-11-30T01:02:03Z".parse().unwrap();
        let interaction = Interaction { informfully_id: "x".into(), article_id, created_at: at };
        assert_eq!(
            serde_json::to_value(&interaction).unwrap(),
            serde_json::json!({ "informfully_id": "x", "articleId": article_id, "createdAt": "2026-11-30T01:02:03Z" })
        );
        let article = TrainingArticle {
            article_id,
            outlet: "ITmedia NEWS".into(),
            primary_category: "tech".into(),
            sub_categories: vec!["ai".into()],
            date_published: at,
        };
        assert_eq!(
            serde_json::to_value(&article).unwrap(),
            serde_json::json!({
                "articleId": article_id,
                "outlet": "ITmedia NEWS",
                "primaryCategory": "tech",
                "subCategories": ["ai"],
                "datePublished": "2026-11-30T01:02:03Z",
            })
        );
    }
}
