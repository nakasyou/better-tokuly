//! The consent to train the news recommender on one's clicks, and the export.
mod common;

use std::{collections::HashMap, os::unix::fs::PermissionsExt as _};

use chrono::{Duration, Utc};
use common::{server::*, *};
use tokuly_proto::feed::*;
use tokuly_testkit::{RpcError, TestUser};
use uuid::Uuid;

async fn consent(ctx: &Ctx, user: Option<&TestUser>) -> Result<NewsTrainingConsent, RpcError> {
    let response: GetNewsTrainingConsentResponse =
        ctx.call(NEWS, "GetNewsTrainingConsent", user, &GetNewsTrainingConsentRequest::default()).await?;
    Ok(response.consent.into_option().expect("the consent"))
}

async fn set(ctx: &Ctx, user: &TestUser, enabled: Option<bool>) -> Result<NewsTrainingConsent, RpcError> {
    let request = SetNewsTrainingConsentRequest { enabled, ..Default::default() };
    let response: SetNewsTrainingConsentResponse =
        ctx.call(NEWS, "SetNewsTrainingConsent", Some(user), &request).await?;
    Ok(response.consent.into_option().expect("the consent"))
}

fn state(enabled: bool, available: bool) -> NewsTrainingConsent {
    NewsTrainingConsent { enabled, available, ..Default::default() }
}

async fn make_minor(ctx: &Ctx, user: &TestUser) {
    sqlx::query("UPDATE users SET birthdate = current_date - interval '15 years' WHERE id = $1")
        .bind(user.id)
        .execute(&ctx.app.core.db)
        .await
        .unwrap();
}

#[tokio::test]
async fn off_until_an_adult_turns_it_on_and_never_for_minors() {
    let ctx = start().await;
    let (adult, minor) = (ctx.app.user("adult").await, ctx.app.user("minor").await);
    make_minor(&ctx, &minor).await;

    assert_eq!(consent(&ctx, Some(&adult)).await.unwrap(), state(false, true), "off by default");
    assert_eq!(set(&ctx, &adult, Some(true)).await.unwrap(), state(true, true));
    assert_eq!(set(&ctx, &adult, Some(true)).await.unwrap(), state(true, true), "on twice is on");
    assert_eq!(consent(&ctx, Some(&adult)).await.unwrap(), state(true, true));
    assert_eq!(set(&ctx, &adult, Some(false)).await.unwrap(), state(false, true));
    assert_eq!(
        set(&ctx, &adult, None).await.unwrap_err().reason,
        "NEWS_TRAINING_CHOICE_REQUIRED",
        "leaving the choice out turns nothing off"
    );

    assert_eq!(consent(&ctx, Some(&minor)).await.unwrap(), state(false, false));
    let refused = set(&ctx, &minor, Some(true)).await.unwrap_err();
    assert_eq!((refused.code.as_str(), refused.reason.as_str()), ("failed_precondition", "NEWS_TRAINING_MINORS"));
    assert_eq!(set(&ctx, &minor, Some(false)).await.unwrap(), state(false, false), "off is always allowed");

    // Someone who said yes and is a minor by their birthdate now (it was
    // corrected) is shown it off, and cannot turn it on again.
    set(&ctx, &adult, Some(true)).await.unwrap();
    make_minor(&ctx, &adult).await;
    assert_eq!(consent(&ctx, Some(&adult)).await.unwrap(), state(false, false));

    assert_eq!(consent(&ctx, None).await.unwrap_err().reason, "SIGN_IN_REQUIRED");
}

#[tokio::test]
async fn the_export_holds_opted_in_adults_clicks_since_they_said_yes() {
    let ctx = start().await;
    let server = FeedServer::start().await;
    let (t, admin) = (token(), ctx.admin().await);
    let items: Vec<Item> = (1..=4)
        .map(|n| {
            Item::new(&format!("Article {n}"), &format!("https://news.example/{t}/{n}"))
                .categories(&[format!("tag-{t}").as_str(), format!("more-{t}").as_str()])
                .published(Utc::now() - Duration::hours(n))
        })
        .collect();
    server.publish(&t, rss(&format!("Feed {t}"), &format!("https://site-{t}.example/"), &items));
    let language = format!("zz-{t}");
    let source = ctx.source_for(&admin, &server.feed_url(&t), &language).await;
    ctx.feed.refresh_source(source.id.parse().unwrap()).await.unwrap();
    let ids: Vec<Uuid> = ctx
        .list_news(None, ListNewsRequest { language, ..Default::default() })
        .await
        .articles
        .iter()
        .map(|a| a.id.parse().unwrap())
        .collect();
    let (a1, a2, a3, removed) = (ids[0], ids[1], ids[2], ids[3]);

    let (yes, no, minor, quitter) = (
        ctx.app.user("yes").await,
        ctx.app.user("no").await,
        ctx.app.user("minor").await,
        ctx.app.user("quitter").await,
    );
    for user in [&yes, &minor, &quitter] {
        set(&ctx, user, Some(true)).await.unwrap();
    }
    for user in [&yes, &no, &minor, &quitter] {
        for id in [a1, a2, a3, removed] {
            ctx.call::<_, RecordNewsClickResponse>(
                NEWS,
                "RecordNewsClick",
                Some(user),
                &RecordNewsClickRequest { article_id: id.to_string(), ..Default::default() },
            )
            .await
            .unwrap();
        }
    }
    let db = &ctx.app.core.db;
    // `yes` said yes 450 days ago, read a1 before that (and not since), a2
    // since but longer ago than an export of 180 days takes.
    for (id, days) in [(a1, 460), (a2, 400)] {
        sqlx::query(
            "UPDATE news_clicks SET last_clicked_at = now() - make_interval(days => $3) - interval '1 minute'
             WHERE user_id = $1 AND article_id = $2",
        )
        .bind(yes.id)
        .bind(id)
        .bind(days)
        .execute(db)
        .await
        .unwrap();
    }
    sqlx::query("UPDATE news_training_opt_ins SET opted_in_at = now() - interval '450 days' WHERE user_id = $1")
        .bind(yes.id)
        .execute(db)
        .await
        .unwrap();
    make_minor(&ctx, &minor).await;
    set(&ctx, &quitter, Some(false)).await.unwrap();
    sqlx::query("UPDATE news_articles SET removed_at = now() WHERE id = $1").bind(removed).execute(db).await.unwrap();

    let ours = [a1, a2, a3, removed];
    let exported = ctx.feed.news_training_set(180).await.unwrap();
    let interactions: Vec<_> = exported.interactions.iter().filter(|i| ours.contains(&i.article_id)).collect();
    assert_eq!(
        interactions.iter().map(|i| i.article_id).collect::<Vec<_>>(),
        vec![a3],
        "only `yes`, only since they said yes, within the days asked for, and not what was taken down"
    );
    assert!(Uuid::parse_str(&interactions[0].informfully_id).is_ok());
    assert_ne!(interactions[0].informfully_id, yes.id.to_string(), "no account ID");
    let wider = ctx.feed.news_training_set(500).await.unwrap();
    let mut names: HashMap<Uuid, &str> = HashMap::new();
    for interaction in wider.interactions.iter().filter(|i| ours.contains(&i.article_id)) {
        names.insert(interaction.article_id, &interaction.informfully_id);
    }
    assert_eq!(names.keys().copied().collect::<std::collections::HashSet<_>>(), [a2, a3].into());
    assert_eq!(names[&a2], names[&a3], "one reader, one name within an export");
    assert_ne!(names[&a3], interactions[0].informfully_id, "and another in the next one");

    let article = exported.articles.iter().find(|a| a.article_id == a3).expect("the article clicked");
    assert_eq!(article.outlet, format!("Feed {t}"));
    assert_eq!(article.primary_category, format!("tag-{t}"));
    assert_eq!(article.sub_categories, vec![format!("more-{t}")]);
    assert!(exported.articles.iter().all(|a| !ours[..2].contains(&a.article_id) && a.article_id != removed));

    // On disk: a new directory for the owner alone, never over an old one.
    let parent = tempfile::tempdir().unwrap();
    let out = parent.path().join("export");
    ctx.feed.export_news_training(&out, 180).await.unwrap();
    assert_eq!(std::fs::metadata(&out).unwrap().permissions().mode() & 0o777, 0o700);
    for file in ["articles.json", "interactions.json"] {
        let path = out.join(file);
        assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600, "{file}");
        let rows: Vec<serde_json::Value> = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert!(rows.iter().any(|row| row["articleId"] == a3.to_string()), "{file}");
    }
    assert!(ctx.feed.export_news_training(&out, 180).await.is_err(), "an existing directory is refused");
}
