//! Attacks on backups after the third review. Each one asserts what `docs/backup.md` promises.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use serde_json::{Value, json};

use crate::backup::{Kit, add, bare, file_of, set_repository};
use crate::changes::git;
use crate::shared::{Machine, Pretend, print_of};
use crate::support::PATIENCE;

fn joined(number: u8, server: &Machine) -> Pretend {
    let mut pretend = Pretend::new(number, server);
    pretend.join(&server.invite());
    pretend
}

fn allow(on: &Machine, machine: &str) {
    let body = json!({ "machine": machine, "allowed": true });
    on.server().post("/shared/control", &body);
}

async fn soon(on: &Machine, is_so: impl Fn(&Value) -> bool) -> (bool, Value) {
    let end = Instant::now() + PATIENCE.min(Duration::from_secs(8));
    loop {
        let state = on.server().get("/backup").json();
        if is_so(&state) || Instant::now() > end {
            return (is_so(&state), state);
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

fn next(by: &mut Pretend, item: &str, content: Value) -> Value {
    let change = by.sign(&by.change(by.number + 1, item, content));
    by.number += 1;
    by.previous = print_of(change["body"].as_str().unwrap());
    change
}

/// The hacked member has seen everything that there is. So it makes up another machine, which says
/// that it saw nothing of this one when it removed it.
fn remove_as_if_never_seen(hacked: &mut Pretend, mac: &Machine, machine: &str) {
    let mut fake = Pretend::new(200, mac);
    fake.group.clone_from(&hacked.group);
    let card = json!({ "name": "x", "addresses": [] });
    hacked.set(&format!("machine/{}", fake.id), card);
    fake.seen = BTreeMap::new();
    fake.set(&format!("machine/{machine}"), json!({ "removed": true }));
}

/// "When a machine that this computer doesn't believe removes another one, its variables stay in new
/// backups."
#[tokio::test]
async fn a_removal_that_saw_nothing_should_not_silently_empty_the_repository() {
    let place = tempfile::tempdir().unwrap();
    let repository = bare(&place, "backups.git");
    let [mut mac, hetzner] = ["This Mac", "hetzner-1"].map(Machine::new);
    mac.stop();
    mac.start_with(&["--backup-seconds", "1"]);
    add(hetzner.server(), "DATABASE_URL", "secret", "made-up-value");
    hetzner.join(&mac, "hetzner-1");
    allow(&hetzner, &mac.id());
    Kit::new(7).give_to(mac.server());
    assert!(soon(&mac, |now| now["has"]["others"] == 1).await.0);
    let answer = set_repository(mac.server(), repository.to_str().unwrap());
    assert_eq!(answer.status, 200, "{}", answer.body);
    let mut hacked = joined(7, &mac);
    hacked.learn(&hacked.give(&[]));
    hacked.set("setting/x", json!(1));
    let count = || git(&repository, &["rev-list", "--count", "main"]);
    // The setting is new, so it saves once more before the attack.
    let end = Instant::now() + PATIENCE;
    while count().trim() == "1" {
        assert!(Instant::now() < end, "it was never saved");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    remove_as_if_never_seen(&mut hacked, &mac, &hetzner.id());
    let state = mac.server().get("/backup").json();
    assert!(
        state["has"]["others"] == 1 || state["missing"] != json!([]),
        "silently not in the backup: {state}"
    );
}

/// mac-mini came in through hetzner-1. When nothing of hetzner-1 counts, it isn't in the group any
/// more, and nobody removed it.
#[tokio::test]
async fn a_removal_should_not_silently_take_those_out_that_came_in_through_the_removed_one() {
    let [mac, hetzner, mini] = Machine::three().await;
    for one in [&hetzner, &mini] {
        add(one.server(), "DATABASE_URL", "secret", "made-up-value");
        allow(one, &mac.id());
    }
    let kit = Kit::new(7);
    kit.give_to(mac.server());
    assert!(soon(&mac, |now| now["has"]["others"] == 2).await.0);
    let mut hacked = joined(7, &mac);
    hacked.learn(&hacked.give(&[]));
    // A machine that hears that it is out starts again with another key.
    let ids = [hetzner.id(), mini.id()];
    remove_as_if_never_seen(&mut hacked, &mac, &ids[0]);
    let backup = kit.open(&file_of(mac.server()));
    let servers = backup["servers"].as_array().unwrap();
    let state = mac.server().get("/backup").json();
    assert!(
        servers.iter().any(|one| one["id"] == ids[1]),
        "mac-mini is not even a server to install again: {} servers, {state}",
        servers.len()
    );
    assert_eq!(state["has"]["others"], 2, "{state}");
    let former = state["former"].as_array().unwrap().iter();
    let names: Vec<_> = former.map(|one| &one["name"]).collect();
    assert_eq!(names, ["hetzner-1", "mac-mini"], "{state}");

    // The user says that it is right. mac-mini came in only through it, and nobody removed that one.
    let remove = |id: &str| {
        let body = json!({ "machine": id });
        mac.server().post("/shared/remove", &body);
        mac.server().get("/backup").json()
    };
    let state = remove(&ids[1]);
    assert_eq!(state["former"][0]["machine"], ids[0], "{state}");
    assert_eq!(state["has"]["others"], 1, "{state}");
    let state = remove(&ids[0]);
    assert_eq!(state["former"], json!([]), "{state}");
    assert_eq!(state["has"]["others"], 0, "{state}");
    let again = json!({ "machine": ids[0] });
    assert_eq!(mac.server().try_post("/shared/remove", &again).status, 400);
}

/// This computer added hetzner-1 itself, after the hacked member came in. The member signs its first
/// change once more, and there it adds hetzner-1. Then it looks as if this computer had only added it
/// again, and hetzner-1 shares one part with all machines that the member made up.
#[tokio::test]
async fn a_back_dated_add_should_not_put_an_honest_server_under_a_hacked_one() {
    let kit = Kit::new(7);
    let [mac, hetzner] = ["This Mac", "hetzner-1"].map(Machine::new);
    let mut hacked = joined(7, &mac);
    hacked.set("setting/x", json!(1));
    for number in 0..6 {
        let value = "v".repeat(32 * 1024);
        add(hetzner.server(), &format!("KEY_{number}"), "secret", &value);
    }
    hetzner.join(&mac, "hetzner-1");
    allow(&hetzner, &mac.id());
    kit.give_to(mac.server());
    assert!(soon(&mac, |now| now["has"]["others"] == 6).await.0);
    hacked.learn(&hacked.give(&[]));
    let card = json!({ "name": "x", "addresses": [] });
    let sealed = [b"age-encryption.org/v1\n".as_slice(), &[7; 46 * 1024]].concat();
    let sealed = BASE64_STANDARD.encode(sealed);
    for key in 100..145 {
        let mut fake = Pretend::new(key, &mac);
        fake.group.clone_from(&hacked.group);
        hacked.set(&format!("machine/{}", fake.id), card.clone());
        let changes: Vec<_> = (0..5)
            .map(|number| {
                let saved = json!({ "sealed": sealed, "kits": [kit.print()], "rev": 1 });
                let item = format!("saved/{number:016}/{}", fake.id);
                next(&mut fake, &item, saved)
            })
            .collect();
        fake.give(&changes);
    }
    let of_hetzner = || {
        let backup = kit.open(&file_of(mac.server()));
        let boxes = backup["boxes"].as_array().unwrap().iter();
        boxes.filter(|one| one["server"] == hetzner.id()).count()
    };
    assert_eq!(of_hetzner(), 6, "before the second history");
    let mut other = Pretend::new(7, &mac);
    other.group.clone_from(&hacked.group);
    other.set(&format!("machine/{}", hetzner.id()), card);
    assert_eq!(of_hetzner(), 6, "after the second history");
}

/// "The last backup in the repository stays until the user chooses Save now." The user starts to add
/// the servers again, and the first one has a variable.
#[tokio::test]
async fn the_last_backup_should_stay_when_a_removed_computer_gets_its_first_server_back() {
    let place = tempfile::tempdir().unwrap();
    let repository = bare(&place, "backups.git");
    let [mut mac, hetzner, mini] = ["This Mac", "hetzner-1", "mac-mini"].map(Machine::new);
    mac.stop();
    mac.start_with(&["--backup-seconds", "1"]);
    for number in 0..3 {
        add(hetzner.server(), &format!("KEY_{number}"), "secret", "x");
    }
    hetzner.join(&mac, "hetzner-1");
    allow(&hetzner, &mac.id());
    Kit::new(7).give_to(mac.server());
    assert!(soon(&mac, |now| now["has"]["others"] == 3).await.0);
    let answer = set_repository(mac.server(), repository.to_str().unwrap());
    assert_eq!(answer.status, 200, "{}", answer.body);
    let count = || git(&repository, &["rev-list", "--count", "main"]);
    let mut hacked = joined(7, &mac);
    hacked.learn(&hacked.give(&[]));
    let gone = json!({ "removed": true });
    let change = next(&mut hacked, &format!("machine/{}", mac.id()), gone);
    hacked.give_raw(&[change]);
    let problem = |now: &Value| now["repository"]["problem"].is_string();
    assert!(soon(&mac, problem).await.0);
    let before = count();
    add(mini.server(), "PORT", "secret", "5173");
    mini.join(&mac, "mac-mini");
    allow(&mini, &mac.id());
    assert!(soon(&mac, |now| now["has"]["others"] == 1).await.0);
    tokio::time::sleep(Duration::from_secs(4)).await;
    let state = mac.server().get("/backup").json();
    assert_eq!(count(), before, "it was replaced: {state}");
}

/// The page opens no file that is larger than 40 MB, and each `"` takes four bytes in it.
#[tokio::test]
async fn settings_of_one_member_should_stay_small_in_the_file() {
    let mac = Machine::new("This Mac");
    let kit = Kit::new(7);
    kit.give_to(mac.server());
    let mut hacked = joined(7, &mac);
    for turn in 0..7 {
        let changes: Vec<_> = (0..10)
            .map(|one| {
                let item = format!("setting/{turn}{one}");
                next(&mut hacked, &item, json!("\"".repeat(30_000)))
            })
            .collect();
        hacked.give(&changes);
    }
    let size = file_of(mac.server()).len();
    assert!(size < 5 * 1024 * 1024, "{size} bytes");
    let state = mac.server().get("/backup").json();
    assert!(state["leftOut"].as_i64() > Some(0), "{state}");
}
