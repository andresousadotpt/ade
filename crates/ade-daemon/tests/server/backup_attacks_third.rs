//! Attacks on backups after the second review. Each one asserts what `docs/backup.md` promises.

use std::time::{Duration, Instant};

use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use serde_json::{Value, json};

use crate::backup::{Kit, add, bare, file_of, restored, set_repository};
use crate::changes::git;
use crate::shared::{Machine, Pretend, print_of, signed};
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

/// Signs the next change without giving it.
fn next(by: &mut Pretend, item: &str, content: Value) -> Value {
    let change = by.sign(&by.change(by.number + 1, item, content));
    by.number += 1;
    by.previous = print_of(change["body"].as_str().unwrap());
    change
}

/// How many changes of this machine there are, as another member hears it.
fn count_of(by: &Pretend, machine: &str) -> u64 {
    let have = &by.give(&[])["offer"]["have"][machine];
    have[0][0].as_u64().unwrap_or(0)
}

/// Nothing on its way can read or write it as JSON. So it goes as text.
#[tokio::test]
async fn a_very_deep_setting_of_one_member_should_come_back_as_it_is() {
    let mac = Machine::new("This Mac");
    let kit = Kit::new(7);
    kit.give_to(mac.server());
    let mut hacked = joined(7, &mac);
    let deep = format!("{}1{}", "{\"0\":".repeat(8_000), "}".repeat(8_000));
    let change = hacked.change(hacked.number + 1, "setting/x", json!("HERE"));
    let body = change.to_string().replace("\"HERE\"", &deep);
    let signature = signed(&hacked.key, "ade-change-1\n", &body);
    hacked.give(&[json!({ "signature": signature, "body": body })]);
    hacked.number += 1;
    let backup = kit.open(&file_of(mac.server()));
    assert_eq!(backup["settings"][0]["content"], deep);
    let back = Machine::new("mac-mini");
    let answer = back.server().post("/backup/restore", &restored(&backup));
    assert_eq!(answer.json()["settings"], 1);
}

/// This Mac, hetzner-1 with six large variables, and a hacked member that made up 45 machines. All
/// of them want more room than there is.
async fn with_made_up_machines(kit: &Kit) -> (Machine, Machine, Pretend) {
    let [mac, hetzner] = ["This Mac", "hetzner-1"].map(Machine::new);
    for number in 0..6 {
        let value = "v".repeat(32 * 1024);
        add(hetzner.server(), &format!("KEY_{number}"), "secret", &value);
    }
    hetzner.join(&mac, "hetzner-1");
    allow(&hetzner, &mac.id());
    kit.give_to(mac.server());
    assert!(soon(&mac, |now| now["has"]["others"] == 6).await.0);
    let mut hacked = joined(7, &mac);
    hacked.learn(&hacked.give(&[]));
    let mut fakes: Vec<_> = (100..145).map(|key| Pretend::new(key, &mac)).collect();
    for fake in &mut fakes {
        fake.group.clone_from(&hacked.group);
        let card = json!({ "name": "x", "addresses": [] });
        hacked.set(&format!("machine/{}", fake.id), card);
    }
    let sealed = [b"age-encryption.org/v1\n".as_slice(), &[7; 46 * 1024]].concat();
    let sealed = BASE64_STANDARD.encode(sealed);
    for fake in &mut fakes {
        let changes: Vec<_> = (0..5)
            .map(|number| {
                let saved = json!({ "sealed": sealed, "kits": [kit.print()], "rev": 1 });
                let item = format!("saved/{number:016}/{}", fake.id);
                next(fake, &item, saved)
            })
            .collect();
        fake.give(&changes);
    }
    (mac, hetzner, hacked)
}

/// Removing a machine adds those that it added once more, in the name of this computer. Then each
/// made-up machine is a branch of its own.
#[tokio::test]
async fn made_up_machines_should_share_one_part_also_when_the_user_removed_their_maker() {
    let kit = Kit::new(7);
    let (mac, hetzner, hacked) = with_made_up_machines(&kit).await;
    let of_hetzner = || {
        let backup = kit.open(&file_of(mac.server()));
        let boxes = backup["boxes"].as_array().unwrap().iter();
        boxes.filter(|one| one["server"] == hetzner.id()).count()
    };
    assert_eq!(of_hetzner(), 6, "while it is there");
    mac.server()
        .post("/shared/remove", &json!({ "machine": hacked.id }));
    assert_eq!(of_hetzner(), 6, "after the user removed it");
}

/// A member without access removes hetzner-1 from the group. Nobody lost a computer, and the next
/// backup has nothing of it.
#[tokio::test]
async fn a_member_should_not_silently_take_an_honest_server_out_of_the_backup() {
    let [mac, hetzner] = ["This Mac", "hetzner-1"].map(Machine::new);
    add(hetzner.server(), "DATABASE_URL", "secret", "made-up-value");
    hetzner.join(&mac, "hetzner-1");
    allow(&hetzner, &mac.id());
    Kit::new(7).give_to(mac.server());
    assert!(soon(&mac, |now| now["has"]["others"] == 1).await.0);
    let mut hacked = joined(7, &mac);
    hacked.learn(&hacked.give(&[]));
    hacked.set(
        &format!("machine/{}", hetzner.id()),
        json!({ "removed": true }),
    );
    let state = mac.server().get("/backup").json();
    assert!(
        state["has"]["others"] == 1 || state["missing"] != json!([]),
        "silently not in the backup: {state}"
    );
}

/// The same with this computer itself. It is alone then, and a new backup would be worse than the
/// one that is there. So the user decides.
#[tokio::test]
async fn a_member_should_not_silently_empty_the_backup_by_removing_this_computer() {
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
    assert_eq!(answer.json()["removed"], false);
    let count = || git(&repository, &["rev-list", "--count", "main"]);
    let before = count();
    let mut hacked = joined(7, &mac);
    hacked.learn(&hacked.give(&[]));
    let gone = json!({ "removed": true });
    let change = next(&mut hacked, &format!("machine/{}", mac.id()), gone);
    hacked.give_raw(&[change]);
    let problem = |now: &Value| now["repository"]["problem"].is_string();
    let (is_said, state) = soon(&mac, problem).await;
    assert!(is_said && state["removed"] == true, "{state}");
    assert_eq!(count(), before, "the last one is still there");
    mac.server().post("/backup/save", &json!({}));
    assert_ne!(count(), before, "the user wants it");
    // From then on it saves by itself again.
    add(mac.server(), "PORT", "secret", "5173");
    let saved = count();
    let end = Instant::now() + PATIENCE;
    while count() == saved {
        assert!(Instant::now() < end, "it was never saved");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// The user deletes a variable of a server that is off. That server may never come back.
#[tokio::test]
async fn a_deleted_variable_should_not_stay_in_new_backups() {
    let [mac, mut hetzner] = ["This Mac", "hetzner-1"].map(Machine::new);
    add(hetzner.server(), "DATABASE_URL", "secret", "made-up-value");
    hetzner.join(&mac, "hetzner-1");
    allow(&hetzner, &mac.id());
    Kit::new(7).give_to(mac.server());
    assert!(soon(&mac, |now| now["has"]["others"] == 1).await.0);
    let id = hetzner.server().get("/variables").json()["variables"][0]["id"].clone();
    let machine = hetzner.id();
    hetzner.stop();
    let body = json!({ "boxes": [{ "id": id, "machine": machine, "sealed": null }] });
    mac.server().post("/shared/variables", &body);
    let state = mac.server().get("/backup").json();
    assert_eq!(state["has"]["others"], 0, "{state}");
}

/// A member without access turns its kit on and off, and makes other ones. An honest server says
/// once about each variable that it is there, and nothing more.
#[tokio::test]
async fn kits_of_a_member_without_access_should_not_fill_the_log_of_a_server() {
    let [mac, hetzner] = ["This Mac", "hetzner-1"].map(Machine::new);
    for number in 0..20 {
        add(hetzner.server(), &format!("KEY_{number}"), "secret", "x");
    }
    hetzner.join(&mac, "hetzner-1");
    let mut hacked = joined(7, &hetzner);
    hacked.learn(&hacked.give(&[]));
    let settled = async |by: &Pretend| {
        let mut last = count_of(by, &hetzner.id());
        loop {
            tokio::time::sleep(Duration::from_millis(400)).await;
            let now = count_of(by, &hetzner.id());
            if now == last {
                return now;
            }
            last = now;
        }
    };
    let before = settled(&hacked).await;
    for turn in 0..10 {
        let item = format!("kit/{}", hacked.id);
        let kit = json!({ "recipient": Kit::new(turn).recipient() });
        hacked.set(&item, kit);
        settled(&hacked).await;
        hacked.set(&item, Value::Null);
        settled(&hacked).await;
    }
    let after = settled(&hacked).await;
    eprintln!("without access: {before} changes before, {after} after 20 turns");
    assert!(after <= before + 20, "{before}, then {after}");

    // With access, each new kit costs the server one change for each variable.
    allow(&hetzner, &hacked.id);
    for turn in 0..5 {
        let item = format!("kit/{}", hacked.id);
        let kit = json!({ "recipient": Kit::new(turn).recipient() });
        hacked.set(&item, kit);
        settled(&hacked).await;
    }
    let last = settled(&hacked).await;
    eprintln!("with access: {last} changes after 5 kits");
}

/// One member says that it has very many variables, and that there are many other machines.
#[tokio::test]
#[ignore = "slow, and only measures"]
async fn many_variables_of_one_member_should_not_make_everything_slow() {
    let mac = Machine::new("This Mac");
    Kit::new(7).give_to(mac.server());
    let mut hacked = joined(7, &mac);
    let time = || {
        let begin = Instant::now();
        assert_eq!(mac.server().get("/backup").status, 200);
        begin.elapsed()
    };
    let before = time();
    for key in 100..145 {
        let fake = Pretend::new(key, &mac);
        let card = json!({ "name": "x", "addresses": [] });
        hacked.set(&format!("machine/{}", fake.id), card);
    }
    let (content, id) = (
        json!({ "sealed": "", "kits": [], "rev": 1 }),
        hacked.id.clone(),
    );
    for turn in 0..19 {
        let changes: Vec<_> = (0..1_000)
            .map(|one| {
                let item = format!("saved/{:016x}/{id}", turn * 1_000 + one);
                next(&mut hacked, &item, content.clone())
            })
            .collect();
        hacked.give(&changes);
    }
    let after = time();
    eprintln!("GET /backup: {before:?} before, {after:?} after");
    assert!(after < Duration::from_secs(1), "{before:?}, then {after:?}");
}
