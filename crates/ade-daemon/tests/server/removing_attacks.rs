//! Attacks on what the app hears of computers that are behind or that go, by somebody who didn't
//! write it. `docs/removing.md` is the contract.

use serde_json::{Value, json};

use crate::phone_far::Two;
use crate::shared::{Machine, Pretend, machine_of};

/// "For links it says that the old permissions count there." The names are in the order of the
/// alphabet, so a hacked server can put 100 of its own before the one that matters.
#[tokio::test]
async fn made_up_settings_should_not_hide_a_link_that_is_still_open() {
    let first = Machine::new("This Mac");
    let mut second = Machine::new("mac-mini");
    second.join(&first, "mac-mini");
    let mut hacked = Pretend::new(9, &first);
    hacked.join(&first.invite());
    let id = second.id();
    let knows = |now: &Value| machine_of(now, &id)["missing"] == 0;
    first.until("mac-mini that knows everything", knows).await;
    second.stop();
    let link = format!("access/{id}/{}", hacked.id);
    first.set(&link, json!({ "level": "none", "projects": null }));
    let has_link = || {
        let behind = machine_of(&first.shared(), &id)["behind"].clone();
        behind.as_array().unwrap().contains(&json!(link))
    };
    assert!(has_link(), "before the attack");
    for number in 0..100 {
        hacked.set(&format!("access/-{number:03}/x"), json!(1));
    }
    assert!(has_link(), "the page would not say that the old one counts");
}

/// A computer that the lost one brought in stays, and it can be the same person. Before it is
/// removed, ADE even stands for it. So the app has to be able to say which ones these are.
#[tokio::test]
async fn the_app_should_hear_which_computers_a_lost_one_brought_in() {
    let first = Machine::new("This Mac");
    let mut hacked = Pretend::new(9, &first);
    hacked.join(&first.invite());
    let second = Pretend::new(10, &first);
    let about = json!({ "name": "mac-mini", "addresses": [] });
    hacked.set(&format!("machine/{}", second.id), about);
    let before = machine_of(&first.shared(), &second.id).to_string();
    first
        .server()
        .post("/shared/remove", &json!({ "machine": hacked.id }));
    let after = machine_of(&first.shared(), &second.id).to_string();
    assert!(before.contains(&hacked.id), "{before}");
    assert!(after.contains(&hacked.id), "{after}");
}

/// Held: a phone hears the names of the servers, and nothing of what one of them lacks.
#[tokio::test]
async fn a_phone_should_not_hear_what_a_server_is_missing() {
    let two = Two::new(true, &[]);
    let own = two.near.server.get("/shared").body;
    assert!(own.contains("\"behind\""), "{own}");
    let seen = two.phone.get("/shared").body;
    assert!(!seen.contains("behind"), "{seen}");
    let far = two.phone.get(&two.at("/shared"));
    assert!(!far.body.contains("behind"), "{} {}", far.status, far.body);
    let schedules = two.phone.get("/schedules");
    assert_ne!(schedules.status, 200, "{}", schedules.body);
}
