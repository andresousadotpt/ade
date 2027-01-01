//! Attacks on backups after the first review. Each one asserts what `docs/backup.md` promises.

use std::fs;
use std::time::{Duration, Instant};

use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use serde_json::{Value, json};

use crate::backup::{Kit, add, bare, file_of, pretend_ssh, restored, set_repository};
use crate::changes::git;
use crate::shared::{Machine, Pretend, machine_of, print_of, signed};
use crate::support::PATIENCE;

const ID: &str = "00112233445566aa";

fn joined(number: u8, server: &Machine) -> Pretend {
    let mut pretend = Pretend::new(number, server);
    pretend.join(&server.invite());
    pretend
}

fn allow(on: &Machine, machine: &str) {
    let body = json!({ "machine": machine, "allowed": true });
    on.server().post("/shared/control", &body);
}

/// The last state, and whether it ever was like this.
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

/// A change whose content is this text, as it is.
fn set_raw(by: &mut Pretend, item: &str, content: &str) {
    let change = by.change(by.number + 1, item, json!("HERE")).to_string();
    let body = change.replace("\"HERE\"", content);
    let signature = signed(&by.key, "ade-change-1\n", &body);
    by.give(&[json!({ "signature": signature, "body": body })]);
    by.number += 1;
    by.previous = print_of(&body);
}

async fn one_setting_against_the_restore(content: &str) {
    let mac = Machine::new("This Mac");
    add(mac.server(), "DATABASE_URL", "secret", "made-up-value");
    mac.set("setting/appearance", json!({ "theme": "dark" }));
    let kit = Kit::new(7);
    kit.give_to(mac.server());
    let mut hacked = joined(7, &mac);
    set_raw(&mut hacked, "setting/x", content);
    let has = mac.server().get("/backup").json()["has"]["settings"].clone();
    assert_eq!(has, 2, "the attack is in the backup");
    let sent = restored(&kit.open(&file_of(mac.server())));
    let new = Machine::new("mac-mini");
    let answer = new.server().try_post("/backup/restore", &sent);
    assert_eq!(answer.status, 200, "{}", answer.body);
}

/// It fits into a change, but the whole request is a little deeper than what this server reads.
#[tokio::test]
async fn a_deep_setting_of_one_member_should_not_stop_the_whole_restore() {
    let deep = format!("{}{}", "[".repeat(126), "]".repeat(126));
    one_setting_against_the_restore(&deep).await;
}

/// 64 KB as the member wrote it, and more as ADE writes it again.
#[tokio::test]
async fn a_setting_that_grows_should_not_stop_the_whole_restore() {
    let grows = format!("[{}1e9]", "1e9,".repeat(16_000));
    one_setting_against_the_restore(&grows).await;
}

/// `mini` gives `hetzner` a variable, or takes it away again.
async fn give_variable(mini: &Machine, hetzner: &Machine, is_there: bool) {
    let has_key = |now: &Value| machine_of(now, &hetzner.id())["recipient"].is_string();
    let now = mini.until("its key", has_key).await;
    let key = machine_of(&now, &hetzner.id())["recipient"].clone();
    let key: age::pq::Recipient = key.as_str().unwrap().parse().unwrap();
    let label = json!({ "id": ID, "name": "DATABASE_URL", "kind": "secret", "project": null, "environment": null });
    let sealed = age::encrypt(&key, format!("{label}\nmade-up-value").as_bytes()).unwrap();
    let sealed = is_there.then(|| BASE64_STANDARD.encode(sealed));
    let body = json!({ "boxes": [{ "id": ID, "machine": hetzner.id(), "sealed": sealed }] });
    mini.server().post("/shared/variables", &body);
    let count = || {
        let all = hetzner.server().get("/variables").json();
        all["variables"].as_array().unwrap().len()
    };
    while count() != usize::from(is_there) {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// Two computers of the user may use hetzner-1, and not each other. One of them gave it a variable.
#[tokio::test]
async fn a_variable_from_another_computer_should_be_in_the_backup_or_missing() {
    let [mac, hetzner, mini] = Machine::three().await;
    allow(&hetzner, &mac.id());
    allow(&hetzner, &mini.id());
    Kit::new(7).give_to(mac.server());
    give_variable(&mini, &hetzner, true).await;
    // hetzner-1 has it, and has sealed it for the kit of this Mac.
    let (is_said, state) = soon(&mac, |now| {
        now["has"]["others"] == 1 || now["missing"] != json!([])
    })
    .await;
    assert!(is_said, "silently not in the backup: {state}");
}

/// The same while this Mac may not use hetzner-1. Nothing is sealed for it, so the variable is
/// missing for as long as it is there.
#[tokio::test]
async fn a_variable_that_this_computer_does_not_get_should_be_missing_while_it_is_there() {
    let [mac, hetzner, mini] = Machine::three().await;
    allow(&hetzner, &mini.id());
    Kit::new(7).give_to(mac.server());
    give_variable(&mini, &hetzner, true).await;
    let is = |now: &Value, missing: usize, others: usize| {
        let count = now["missing"][0]["count"].as_u64().unwrap_or(0);
        count == missing as u64 && now["has"]["others"] == others
    };
    let (is_missing, state) = soon(&mac, |now| is(now, 1, 0)).await;
    assert!(is_missing, "{state}");
    allow(&hetzner, &mac.id());
    let (is_there, state) = soon(&mac, |now| is(now, 0, 1)).await;
    assert!(is_there, "{state}");
    let no = json!({ "machine": mac.id(), "allowed": false });
    hetzner.server().post("/shared/control", &no);
    let (is_missing, state) = soon(&mac, |now| is(now, 1, 0)).await;
    assert!(is_missing, "{state}");
    give_variable(&mini, &hetzner, false).await;
    let (is_gone, state) = soon(&mac, |now| is(now, 0, 0)).await;
    assert!(is_gone, "{state}");
}

/// The same, the other way round: hetzner-1 had it, and the other computer deleted it there.
#[tokio::test]
async fn a_variable_that_another_computer_deleted_should_not_be_missing_for_ever() {
    let [mac, hetzner, mini] = Machine::three().await;
    add(hetzner.server(), "DATABASE_URL", "secret", "made-up-value");
    allow(&hetzner, &mac.id());
    allow(&hetzner, &mini.id());
    Kit::new(7).give_to(mac.server());
    assert!(soon(&mac, |now| now["has"]["others"] == 1).await.0);
    let id = hetzner.server().get("/variables").json()["variables"][0]["id"].clone();
    let has = |now: &Value| !now["variables"].as_array().unwrap().is_empty();
    mini.until("its box", has).await;
    let body = json!({ "boxes": [{ "id": id, "machine": hetzner.id(), "sealed": null }] });
    mini.server().post("/shared/variables", &body);
    assert!(soon(&mac, |now| now["has"]["others"] == 0).await.0);
    let list = hetzner.server().get("/variables").json();
    assert_eq!(list["variables"], json!([]));
    let (is_gone, state) = soon(&mac, |now| now["missing"] == json!([])).await;
    assert!(is_gone, "{state}");
}

/// The machines that it made up are one branch under it. So it makes them, and removes itself.
#[tokio::test]
async fn made_up_machines_should_share_one_part_also_when_their_maker_is_gone() {
    let kit = Kit::new(7);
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
        let mut changes = Vec::new();
        for number in 0..5 {
            let id = format!("{number:016}");
            let saved = json!({ "sealed": sealed, "kits": [kit.print()], "rev": 1 });
            for (item, content) in [("variable", json!({ "sealed": "x" })), ("saved", saved)] {
                let item = format!("{item}/{id}/{}", fake.id);
                let change = fake.sign(&fake.change(fake.number + 1, &item, content));
                fake.number += 1;
                fake.previous = print_of(change["body"].as_str().unwrap());
                changes.push(change);
            }
        }
        fake.give(&changes);
    }
    let of_hetzner = || {
        let backup = kit.open(&file_of(mac.server()));
        let boxes = backup["boxes"].as_array().unwrap().iter();
        boxes.filter(|one| one["server"] == hetzner.id()).count()
    };
    assert_eq!(of_hetzner(), 6, "while it is there");
    hacked.set(
        &format!("machine/{}", hacked.id),
        json!({ "removed": true }),
    );
    assert_eq!(of_hetzner(), 6, "after it left");
}

/// The user ticks a name when they restore. This one took the name of hetzner-1, and gave
/// hetzner-1 another one, so there are no two equal names.
#[tokio::test]
async fn a_member_should_not_change_places_with_an_honest_server() {
    let kit = Kit::new(7);
    let [mac, hetzner] = ["This Mac", "hetzner-1"].map(Machine::new);
    hetzner.join(&mac, "hetzner-1");
    kit.give_to(mac.server());
    let mut hacked = joined(7, &mac);
    hacked.learn(&hacked.give(&[]));
    for (id, name) in [(hetzner.id(), "homelab"), (hacked.id.clone(), "hetzner-1")] {
        let card = json!({ "name": name, "addresses": [] });
        hacked.set(&format!("machine/{id}"), card);
    }
    let backup = kit.open(&file_of(mac.server()));
    let mut servers = backup["servers"].as_array().unwrap().iter();
    let honest = servers.find(|one| one["id"] == hetzner.id()).unwrap();
    assert_eq!(honest["name"], "hetzner-1", "{}", backup["servers"]);
}

/// "It refuses a folder with links in it, because Git would write where they lead."
#[tokio::test]
async fn links_under_the_objects_should_be_refused() {
    let place = tempfile::tempdir().unwrap();
    let repository = bare(&place, "backups.git");
    let outside = place.path().join("outside");
    fs::create_dir(&outside).unwrap();
    for number in 0..=255 {
        let link = repository.join("objects").join(format!("{number:02x}"));
        std::os::unix::fs::symlink(&outside, link).unwrap();
    }
    let mac = Machine::new("This Mac");
    Kit::new(7).give_to(mac.server());
    let answer = set_repository(mac.server(), repository.to_str().unwrap());
    let count = fs::read_dir(&outside).unwrap().count();
    assert_eq!(count, 0, "{} {}", answer.status, answer.body);
}

/// Somebody who can write to a stick takes the folder away, and puts a link in its place. It leads to
/// a bare repository of another project.
#[tokio::test]
async fn a_link_in_the_place_of_the_repository_should_be_refused() {
    let place = tempfile::tempdir().unwrap();
    let project = bare(&place, "acme-api.git");
    let stick = place.path().join("stick");
    fs::create_dir(&stick).unwrap();
    let repository = stick.join("backups.git");
    fs::create_dir(&repository).unwrap();
    git(&repository, &["init", "--quiet", "--bare", "-b", "main"]);
    let mac = Machine::new("This Mac");
    Kit::new(7).give_to(mac.server());
    let url = repository.to_str().unwrap();
    assert_eq!(set_repository(mac.server(), url).status, 200);
    fs::remove_dir_all(&repository).unwrap();
    std::os::unix::fs::symlink(&project, &repository).unwrap();
    let answer = mac.server().try_post("/backup/save", &json!({}));
    let refs = git(&project, &["for-each-ref"]);
    assert_eq!(refs, "", "{} {}", answer.status, answer.body);
    assert_eq!(answer.status, 400);

    // The same with a folder above it.
    fs::remove_file(&repository).unwrap();
    fs::remove_dir(&stick).unwrap();
    let other = place.path().join("other");
    fs::create_dir(&other).unwrap();
    let other_project = other.join("backups.git");
    fs::rename(&project, &other_project).unwrap();
    std::os::unix::fs::symlink(&other, &stick).unwrap();
    let answer = mac.server().try_post("/backup/save", &json!({}));
    let refs = git(&other_project, &["for-each-ref"]);
    assert_eq!(refs, "", "{} {}", answer.status, answer.body);
    assert_eq!(answer.status, 400);
}

/// 62 machines that all added each other. Each question about the backup walks over all of that,
/// and nothing else of the shared settings works meanwhile.
#[tokio::test]
async fn machines_that_added_each_other_should_not_make_everything_slow() {
    let mac = Machine::new("This Mac");
    Kit::new(7).give_to(mac.server());
    let mut hacked = joined(7, &mac);
    let mut fakes: Vec<_> = (100..161).map(|key| Pretend::new(key, &mac)).collect();
    let ids: Vec<_> = fakes.iter().map(|one| one.id.clone()).collect();
    for fake in &mut fakes {
        fake.group.clone_from(&hacked.group);
        let card = json!({ "name": "x", "addresses": [] });
        hacked.set(&format!("machine/{}", fake.id), card);
    }
    let time = || {
        let begin = Instant::now();
        assert_eq!(mac.server().get("/backup").status, 200);
        begin.elapsed()
    };
    let before = time();
    for fake in &mut fakes {
        let mut changes = Vec::new();
        for id in ids.iter().filter(|id| **id != fake.id) {
            let card = json!({ "name": "x", "addresses": [] });
            let change = fake.change(fake.number + 1, &format!("machine/{id}"), card);
            let change = fake.sign(&change);
            fake.number += 1;
            fake.previous = print_of(change["body"].as_str().unwrap());
            changes.push(change);
        }
        fake.give(&changes);
    }
    let after = time();
    eprintln!("GET /backup: {before:?} before, {after:?} after");
    assert!(after < Duration::from_secs(1), "{before:?}, then {after:?}");
}

/// More than 1 GB in one commit. Slow, and needs 4 GB of disk.
#[tokio::test]
#[ignore = "slow and large"]
async fn a_host_should_not_fill_the_disk() {
    let place = tempfile::tempdir().unwrap();
    let repository = bare(&place, "backups.git");
    let blob = place.path().join("blob");
    let made = std::process::Command::new("dd")
        .args(["if=/dev/urandom", "bs=1M", "count=1300"])
        .arg(format!("of={}", blob.display()))
        .status();
    assert!(made.unwrap().success());
    let id = git(&repository, &["hash-object", "-w", blob.to_str().unwrap()]);
    let list = place.path().join("list");
    fs::write(
        &list,
        format!("100644 blob {id}\tade-backup-00000000.age\n"),
    )
    .unwrap();
    let tree = std::process::Command::new("sh")
        .args(["-c", "git mktree < \"$0\"", list.to_str().unwrap()])
        .current_dir(&repository)
        .output()
        .unwrap();
    let tree = String::from_utf8(tree.stdout).unwrap();
    let commit = git(&repository, &["commit-tree", "-m", "x", tree.trim()]);
    git(&repository, &["update-ref", "refs/heads/main", &commit]);
    let mac = Machine::new("This Mac");
    pretend_ssh(mac.folder.path());
    let url = format!("me@example.com:{}", repository.display());
    let answer = mac
        .server()
        .try_post("/backup/fetch", &json!({ "url": url }));
    assert!(
        answer.body.contains("1 GB"),
        "{} {}",
        answer.status,
        answer.body
    );
    assert!(!mac.folder.path().join("backup.git").exists());
}

/// One member can sign 20,000 changes. The computer that restores can't sign so many for itself.
#[tokio::test]
async fn very_many_settings_of_one_member_should_not_stop_the_whole_restore() {
    let mac = Machine::new("This Mac");
    add(mac.server(), "DATABASE_URL", "secret", "made-up-value");
    mac.set("setting/appearance", json!({ "theme": "dark" }));
    let kit = Kit::new(7);
    kit.give_to(mac.server());
    let mut hacked = joined(7, &mac);
    for _ in 0..20 {
        let mut changes = Vec::new();
        for _ in 0..1_000 {
            let number = hacked.number + 1;
            let change = hacked.change(number, &format!("setting/{number}"), json!(1));
            let change = hacked.sign(&change);
            hacked.number = number;
            hacked.previous = print_of(change["body"].as_str().unwrap());
            changes.push(change);
        }
        hacked.give(&changes);
    }
    let sent = restored(&kit.open(&file_of(mac.server())));
    let new = Machine::new("mac-mini");
    let begin = Instant::now();
    let answer = new.server().try_post("/backup/restore", &sent);
    eprintln!("restore: {:?}", begin.elapsed());
    assert_eq!(answer.status, 200, "{}", answer.body);
    // The one of this computer comes first, and there is room for many changes after it.
    new.until_it_has("setting/appearance", json!({ "theme": "dark" }))
        .await;
    assert_eq!(answer.json()["settings"], 1_000);
    assert_eq!(mac.server().get("/backup").json()["leftOut"], 19_001);
}
