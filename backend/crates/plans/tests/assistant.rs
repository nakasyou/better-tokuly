//! The plans an assistant may be told about (`Plans::plans_for_assistant`,
//! Tokuly Bot's `BOT_TOOL_PLANS`): the person's own, not declined, not over.
mod common;

use chrono::{Duration, Utc};
use common::*;
use tokuly_plans::{PlanAnswer, PlanWhen};
use tokuly_proto::plans::*;
use tokuly_testkit::TestUser;

#[tokio::test]
async fn an_assistant_is_told_the_plans_the_person_is_in_and_what_they_need_of_them() {
    let ctx = start().await;
    let people = ctx.group(&["aoi", "ren", "mika"]).await;
    let (aoi, ren, mika) = (&people[0], &people[1], &people[2]);

    let soon = Utc::now() + Duration::days(1);
    let karaoke = ctx
        .create_plan(
            ren,
            CreatePlanRequest {
                place: PlanPlace { name: "渋谷駅 ハチ公前".into(), ..Default::default() }.into(),
                description: "ren だけが知ってる話".into(),
                ..plan_at("カラオケ", soon, &[aoi])
            },
        )
        .await;
    ctx.rsvp(aoi, &karaoke.id, Rsvp::RSVP_GOING).await;
    let declined = ctx.create_plan(mika, plan_at("映画", soon + Duration::hours(3), &[aoi])).await;
    ctx.rsvp(aoi, &declined.id, Rsvp::RSVP_DECLINED).await;
    ctx.create_plan(aoi, plan_at("自分の勉強会", soon + Duration::days(1), &[])).await;
    ctx.create_plan(mika, plan_at("aoi のいない予定", soon, &[])).await;
    // mika hosts it, ren co-hosts it: either may have written its title and place.
    ctx.befriend(mika, ren).await;
    let party = ctx.create_plan(mika, plan_at("部活の打ち上げ", soon + Duration::hours(2), &[aoi, ren])).await;
    ctx.rsvp(aoi, &party.id, Rsvp::RSVP_GOING).await;
    let _: SetPlanRoleResponse = ctx
        .call(
            PLANS,
            "SetPlanRole",
            mika,
            &SetPlanRoleRequest {
                plan_id: party.id.clone(),
                user_id: ren.id.to_string(),
                role: PlanRole::PLAN_ROLE_CO_HOST.into(),
                ..Default::default()
            },
        )
        .await
        .expect("make ren a co-host");

    let told = ctx.plans.plans_for_assistant(aoi.id).await.unwrap();
    let titles: Vec<&str> = told.iter().map(|plan| plan.title.as_str()).collect();
    assert_eq!(
        titles,
        ["カラオケ", "部活の打ち上げ", "自分の勉強会"],
        "soonest first; not declined, not someone else's"
    );
    let first = &told[0];
    assert_eq!(first.place_name, "渋谷駅 ハチ公前");
    assert_eq!((first.answer, first.hosting), (PlanAnswer::Going, false));
    assert!(matches!(&first.when, PlanWhen::At { time_zone, .. } if time_zone == "Asia/Tokyo"));
    assert!(first.when.describe().ends_with("(Asia/Tokyo)"));
    assert!(told[2].hosting);
    // Every organizer, for their consent: the host, and the co-hosts.
    assert_eq!(first.organizer_ids, [ren.id]);
    let mut organizers = told[1].organizer_ids.clone();
    organizers.sort();
    let mut expected = vec![mika.id, ren.id];
    expected.sort();
    assert_eq!((organizers, told[1].hosting), (expected, false));
    assert_eq!(told[2].organizer_ids, [aoi.id]);

    // A block either way takes an organizer's plans away, even one the person is going to: the
    // plan ren hosts, and the one ren co-hosts.
    ctx.block(ren, aoi).await;
    let told = ctx.plans.plans_for_assistant(aoi.id).await.unwrap();
    let titles: Vec<&str> = told.iter().map(|plan| plan.title.as_str()).collect();
    assert_eq!(titles, ["自分の勉強会"]);
    let after = ctx.create_plan(mika, plan_at("mika の予定", soon, &[aoi])).await;
    ctx.rsvp(aoi, &after.id, Rsvp::RSVP_GOING).await;
    ctx.block(aoi, mika).await;
    let told = ctx.plans.plans_for_assistant(aoi.id).await.unwrap();
    assert!(told.iter().all(|plan| plan.title != "mika の予定"), "the person's own block too");
}

async fn set_role(ctx: &Ctx, host: &TestUser, plan_id: &str, user: &TestUser, role: PlanRole) {
    let request = SetPlanRoleRequest {
        plan_id: plan_id.to_owned(),
        user_id: user.id.to_string(),
        role: role.into(),
        ..Default::default()
    };
    let _: SetPlanRoleResponse = ctx.call(PLANS, "SetPlanRole", host, &request).await.expect("set role");
}

/// Each plan's title and place authors, as `user`'s assistant is told.
async fn authors(ctx: &Ctx, user: &TestUser) -> Vec<(Vec<uuid::Uuid>, Vec<uuid::Uuid>)> {
    let told = ctx.plans.plans_for_assistant(user.id).await.unwrap();
    told.into_iter().map(|plan| (plan.title_authors, plan.place_authors)).collect()
}

async fn update(ctx: &Ctx, user: &TestUser, request: UpdatePlanRequest) {
    let _: UpdatePlanResponse = ctx.call(PLANS, "UpdatePlan", user, &request).await.expect("update plan");
}

#[tokio::test]
async fn whoever_wrote_a_plans_title_or_place_stays_its_author_per_field() {
    let ctx = start().await;
    let people = ctx.group(&["aoi", "ren", "mika"]).await;
    let (aoi, ren, mika) = (&people[0], &people[1], &people[2]);
    ctx.befriend(mika, ren).await;
    let soon = Utc::now() + Duration::days(1);
    let plan = ctx
        .create_plan(
            mika,
            CreatePlanRequest {
                place: PlanPlace { name: "駅前".into(), ..Default::default() }.into(),
                ..plan_at("体育祭の打ち上げ", soon, &[aoi, ren])
            },
        )
        .await;
    let undecided = ctx.create_plan(mika, plan_at("どこか行こう", soon + Duration::hours(1), &[aoi])).await;
    // The host wrote the title and the place; no place, no place author.
    assert_eq!(authors(&ctx, aoi).await, [(vec![mika.id], vec![mika.id]), (vec![mika.id], vec![])]);

    // A co-host changing something else writes no words; fixing the title makes them an author of it only.
    set_role(&ctx, mika, &plan.id, ren, PlanRole::PLAN_ROLE_CO_HOST).await;
    let id = plan.id.clone();
    update(
        &ctx,
        ren,
        UpdatePlanRequest { plan_id: id.clone(), description: Some("持ち物なし".into()), ..Default::default() },
    )
    .await;
    assert_eq!(authors(&ctx, aoi).await[0], (vec![mika.id], vec![mika.id]));
    update(
        &ctx,
        ren,
        UpdatePlanRequest {
            plan_id: id.clone(), title: Some("体育祭の打ち上げ!".into()), ..Default::default()
        },
    )
    .await;
    assert_eq!(authors(&ctx, aoi).await[0], (vec![mika.id, ren.id], vec![mika.id]));
    // A place set later is its setter's.
    let place = PlanPlace { name: "カラオケ館".into(), ..Default::default() };
    update(&ctx, mika, UpdatePlanRequest { plan_id: undecided.id.clone(), place: place.into(), ..Default::default() })
        .await;
    assert_eq!(authors(&ctx, aoi).await[1], (vec![mika.id], vec![mika.id]));

    // A guest again, ren still wrote the title: an author, not an organizer.
    set_role(&ctx, mika, &plan.id, ren, PlanRole::PLAN_ROLE_GUEST).await;
    let told = ctx.plans.plans_for_assistant(aoi.id).await.unwrap();
    assert_eq!(told[0].organizer_ids, [mika.id]);
    assert_eq!(told[0].title_authors, [mika.id, ren.id]);

    // And a block with an author takes the plan away like one with an organizer.
    ctx.block(aoi, ren).await;
    let titles: Vec<String> =
        ctx.plans.plans_for_assistant(aoi.id).await.unwrap().into_iter().map(|plan| plan.title).collect();
    assert_eq!(titles, ["どこか行こう"]);
}
