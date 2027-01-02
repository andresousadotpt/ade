//! The second look at a computer that only controls others.

use std::time::{Duration, Instant};

use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use serde_json::{Value, json};

use crate::shared::{Machine, machine_of};
use crate::support::PATIENCE_FOR_CLIENTS;

const ID: &str = "00112233445566aa";

async fn give(home: &Machine, to: &str, id: &str, name: &str) {
    let has_key = |now: &Value| machine_of(now, to)["recipient"].is_string();
    let now = home.until("its key", has_key).await;
    let key: age::pq::Recipient = machine_of(&now, to)["recipient"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap();
    let label = json!({ "id": id, "name": name, "kind": "secret", "project": null, "environment": "development" });
    let text = format!("{label}\nmade-up");
    let sealed = BASE64_STANDARD.encode(age::encrypt(&key, text.as_bytes()).unwrap());
    let body = json!({ "boxes": [{ "id": id, "machine": to, "sealed": sealed }] });
    assert_eq!(
        home.server().try_post("/shared/variables", &body).status,
        200
    );
}

fn take(home: &Machine, to: &str, id: &str) {
    let body = json!({ "boxes": [{ "id": id, "machine": to, "sealed": null }] });
    assert_eq!(
        home.server().try_post("/shared/variables", &body).status,
        200
    );
}

fn names(machine: &Machine) -> Vec<String> {
    let all = machine.server().get("/variables").json();
    let all = all["variables"].as_array().unwrap().iter();
    all.map(|one| one["name"].as_str().unwrap().to_owned())
        .collect()
}

async fn until_names(machine: &Machine, wanted: &[&str]) {
    let end = Instant::now() + PATIENCE_FOR_CLIENTS;
    while names(machine) != wanted {
        assert!(
            Instant::now() < end,
            "{:?} and not {wanted:?}",
            names(machine)
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

fn boxes_of(now: &Value, machine: &str) -> usize {
    now["variables"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|one| one["machine"] == machine)
        .count()
}

/// The laptop has a secret of its own, and gave it to hetzner-1. It lets nobody in, which is how
/// every computer starts. Then it becomes a client. mac-mini presses Delete.
#[tokio::test]
async fn delete_should_not_hide_what_a_client_keeps() {
    let [mut laptop, hetzner, mini] = Machine::three().await;
    let id = laptop.id();
    give(&laptop, &id, ID, "TOKEN").await;
    until_names(&laptop, &["TOKEN"]).await;
    mini.until("its box", |now| boxes_of(now, &id) == 1).await;
    laptop.start_as_client();
    take(&mini, &id, ID); // what the button does for each holder
    mini.set("setting/theme", json!("dark"));
    laptop.until_it_has("setting/theme", json!("dark")).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(
        names(&laptop),
        ["TOKEN"],
        "the premise: it takes nothing from mac-mini"
    );
    let now = mini.shared();
    let shown = boxes_of(&now, &id);
    mini.server()
        .post("/shared/remove", &json!({ "machine": id }));
    let removed = mini.shared()["removed"].clone();
    drop(hetzner);
    assert!(
        shown == 1 && removed.as_array().unwrap().len() == 1,
        "the laptop still has it. Boxes that mac-mini shows: {shown}. After the removal: {removed}"
    );
}

/// Server, client, server, and so on, with something for it each time.
#[tokio::test]
async fn a_member_that_switches_all_the_time_should_end_up_right() {
    let [mac, mut hetzner, _mini] = Machine::three().await;
    let id = hetzner.id();
    let allow = json!({ "machine": mac.id(), "allowed": true });
    hetzner.server().post("/shared/control", &allow);
    let mut wanted = vec!["A0"];
    give(&mac, &id, "0000000000000000", "A0").await;
    until_names(&hetzner, &wanted).await;
    for (round, name) in [(1, "A1"), (2, "A2"), (3, "A3")] {
        hetzner.start_as_client();
        let one = format!("000000000000000{round}");
        let gone = format!("000000000000000{}", round - 1);
        give(&mac, &id, &one, name).await;
        // Given and taken away while it waits.
        give(&mac, &id, "00000000000000ff", "NEVER").await;
        take(&mac, &id, "00000000000000ff");
        take(&mac, &id, &gone);
        until_names(&hetzner, &[]).await;
        // Once more as a client, as after a restart of the app.
        hetzner.start_as_client();
        assert!(names(&hetzner).is_empty());
        hetzner.stop();
        hetzner.port = 0;
        hetzner.start();
        wanted = vec![name];
        until_names(&hetzner, &wanted).await;
    }
    assert_eq!(hetzner.id(), id);
    let now = mac.until("one box", |now| boxes_of(now, &id) == 1).await;
    assert_eq!(machine_of(&now, &id)["client"], false);
    assert_eq!(names(&hetzner), wanted);
}

/// A client whose own variable is taken away by its own app.
#[tokio::test]
async fn a_client_should_lose_its_own_variable_when_its_own_app_says_so() {
    let [mut laptop, hetzner, _mini] = Machine::three().await;
    let id = laptop.id();
    give(&laptop, &id, ID, "TOKEN").await;
    until_names(&laptop, &["TOKEN"]).await;
    laptop.start_as_client();
    assert_eq!(boxes_of(&laptop.shared(), &id), 1);
    take(&laptop, &id, ID);
    until_names(&laptop, &[]).await;
    hetzner.until("no box", |now| boxes_of(now, &id) == 0).await;
}

/// The laptop lets mac-mini in, so it does lose the variable, and everyone hears that from it.
#[tokio::test]
async fn a_client_should_say_that_it_lost_what_another_one_took_away() {
    let [mut laptop, hetzner, mini] = Machine::three().await;
    let id = laptop.id();
    give(&laptop, &id, ID, "TOKEN").await;
    until_names(&laptop, &["TOKEN"]).await;
    let allow = json!({ "machine": mini.id(), "allowed": true });
    laptop.server().post("/shared/control", &allow);
    mini.until("its box", |now| boxes_of(now, &id) == 1).await;
    laptop.start_as_client();
    take(&mini, &id, ID);
    until_names(&laptop, &[]).await;
    mini.until("no box", |now| boxes_of(now, &id) == 0).await;
    mini.server()
        .post("/shared/remove", &json!({ "machine": id }));
    assert!(mini.shared()["removed"].as_array().unwrap().is_empty());
    drop(hetzner);
}
