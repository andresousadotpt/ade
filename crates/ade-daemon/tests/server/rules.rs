//! What all servers of a group agreed on, and each one enforces. `docs/settings.md` is the contract.

use serde_json::{Value, json};

use crate::agents::{Home, text};
use crate::changes::repository;
use crate::helpers::{hand, wait};
use crate::links::{three, until};
use crate::schedules::{HOUR, Timed};
use crate::setups::{propose, session, start};

fn set(home: &Home, name: &str, content: Value) {
    let body = json!({ "item": format!("setting/{name}"), "content": content });
    home.server.post("/shared/items", &body);
}

/// What the agent does when its session has cost this much.
fn costs(amount: f64) -> String {
    let cost = json!({
        "sessionUpdate": "usage_update", "used": 1, "size": 2,
        "cost": { "amount": amount, "currency": "USD" },
    });
    format!("usage {}", json!({ "updates": [cost], "usage": {} }))
}

fn limit(amount: u32) -> Value {
    json!({ "hours": null, "cost": { "amount": amount, "currency": "USD" } })
}

#[tokio::test]
async fn at_a_limit_nothing_should_start_without_the_user() {
    let timed = Timed::new();
    let home = &timed.home;
    set(home, "limits", limit(2));
    let id = timed.save(&timed.schedule("hello", json!({})));
    let mut chat = home.start("hello").await;
    chat.done().await;
    let helper = chat.hands("Look", "hello", json!({})).await;
    chat.learns(&helper).await;
    timed.set(2 * HOUR);
    assert_eq!(timed.ended(&id, 1).await["state"], "news");

    chat.done().await;
    chat.say(&costs(2.5)).await;
    let reason = "The limit of 2 USD in 30 days";
    let used = home.server.get("/limits").json();
    assert_eq!(used["reached"], json!(reason));
    assert_eq!(used["costs"], json!([{ "currency": "USD", "amount": 2.5 }]));
    for more in [json!({}), json!({ "helper": helper })] {
        let told = chat.replies(&hand("Look", "hello", more)).await;
        assert!(told.contains(reason), "{told}");
    }
    timed.set(4 * HOUR);
    let run = timed.ended(&id, 2).await;
    assert_eq!(
        (&run["state"], &run["note"]),
        (&json!("skipped"), &json!(reason))
    );

    // The user can always go on.
    assert_eq!(timed.by_hand(&id).await["state"], "news");
    chat.say("hello").await;
    let mut next = home.start("hello").await;
    next.done().await;
    set(home, "limits", Value::Null);
    timed.set(6 * HOUR);
    assert_eq!(timed.ended(&id, 4).await["state"], "news");
}

#[tokio::test]
async fn another_server_should_keep_its_own_limit() {
    let [_, hetzner, mini] = three().await;
    set(&mini.home, "limits", limit(1));
    let item = json!("setting/limits");
    let has = |now: &Value| {
        let mut all = now["items"].as_array().unwrap().iter();
        all.any(|one| one["item"] == item)
    };
    until(&hetzner.home, "limits", has).await;
    let mut there = mini.home.start("hello").await;
    there.done().await;
    there.say(&costs(3.0)).await;
    let access = json!({ "level": "full", "projects": null });
    let link = format!("access/{}/{}", mini.id, hetzner.id);
    let body = json!({ "item": link, "content": access });
    mini.home.server.post("/shared/items", &body);
    until(&hetzner.home, "link", |now| {
        let mut all = now["items"].as_array().unwrap().iter();
        all.any(|one| one["item"] == link && one["content"]["level"] == "full")
    })
    .await;
    let mut chat = hetzner.home.start("hello").await;
    chat.done().await;
    // hetzner-1 has used nothing, so it may have helpers.
    let own = chat.hands("Look", "hello", json!({})).await;
    chat.learns(&own).await;
    let more = json!({ "server": "mac-mini", "agent": "fake" });
    let far = chat.hands("Far", "hello", more).await;
    let row = chat.ended(&far).await;
    let problem = row["problem"].as_str().unwrap_or_default();
    assert!(problem.contains("The limit of 1 USD in 30 days"), "{row:#}");
}

#[tokio::test]
async fn no_setup_should_edit_without_asking_when_the_user_says_so() {
    let mut home = Home::new(&[]);
    repository(&home);
    let mut chat = start(&home, json!({ "permission": "edits" })).await;
    chat.done().await;
    let folder = session(&home, &chat.id)["folder"].clone();
    let edit = propose(
        "edit",
        &format!("{}/src/new.rs", folder.as_str().unwrap()),
        json!({}),
    );
    assert_eq!(text(&chat.say(&edit).await), "Answer: allow-once");

    set(&home, "edits", json!("never"));
    let id = chat.id.clone();
    let asks = || (session(&home, &id)["permission"] == "ask").then_some(());
    wait("session that asks", asks).await;
    chat.send(&edit).await;
    let ask = chat.asks(1).await.remove(0);
    chat.answer(&ask, "reject").await;
    chat.done().await;
    drop(chat);
    let next = start(&home, json!({ "permission": "edits" })).await;
    assert_eq!(session(&home, &next.id)["permission"], "ask");
    drop(next);

    // From the first moment after a restart.
    home.restart();
    let next = start(&home, json!({ "permission": "edits" })).await;
    assert_eq!(session(&home, &next.id)["permission"], "ask");
    set(&home, "edits", json!("setup"));
    let allowed = async || {
        let chat = start(&home, json!({ "permission": "edits" })).await;
        session(&home, &chat.id)["permission"] == "edits"
    };
    // The server hears it a moment later.
    while !allowed().await {}
}

#[test]
fn rules_that_make_no_sense_should_not_be_saved() {
    let home = Home::new(&[]);
    for (name, content) in [
        ("limits", json!({ "hours": 0, "cost": null })),
        ("limits", json!("none")),
        ("edits", json!(true)),
    ] {
        let body = json!({ "item": format!("setting/{name}"), "content": content });
        assert_eq!(home.server.try_post("/shared/items", &body).status, 400);
    }
}
