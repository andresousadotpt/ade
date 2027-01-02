//! More attacks by a machine that was in the group, or still is, with real servers on the other side.

use std::collections::VecDeque;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::Mutex;
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::hacked::{Answered, between, card, database, place, with_key_of};
use crate::shared::{
    Machine, Pretend, copy, count, item_of, machine_of, print_of, restore, signed, until_same,
};

fn removed() -> Value {
    json!({ "removed": true })
}

/// Removed by the machine that began the group, it says that it was the other way round. That one is
/// out, too, and nobody else.
#[tokio::test]
async fn a_removed_machine_should_not_throw_out_third_ones() {
    let [first, second, third] = Machine::three().await;
    let mut hacked = Pretend::new(7, &first);
    hacked.join(&first.invite());
    first
        .server()
        .post("/shared/remove", &json!({ "machine": hacked.id }));
    first.until_the_others_know().await;
    let ids = [second.id(), third.id()];
    let mut thief = Pretend::new(7, &second);
    thief.group.clone_from(&hacked.group);
    // It says to have known nothing of the first one.
    let change = thief.change(1, &format!("machine/{}", first.id()), removed());
    let change = thief.sign(&change);
    thief.give_raw(std::slice::from_ref(&change));
    // The same change again, at the door of the third one.
    (thief.port, thief.other) = (third.port, third.id());
    thief.give_raw(&[change]);
    // It hears of it when it asks.
    first.set("setting/news", json!(1));
    first.until("new group", |now| count(now) == 1).await;
    until_same(&[&second, &third]).await;
    assert_eq!([second.id(), third.id()], ids);
    assert_eq!([&second, &third].map(|one| count(&one.shared())), [2, 2]);
}

/// The key of a machine that left is used once more.
#[tokio::test]
async fn the_key_of_a_machine_that_left_should_be_worth_nothing() {
    let [first, second, third] = Machine::three().await;
    until_same(&[&first, &second, &third]).await;
    let thief = with_key_of(&first, &second);
    let ids = [second.id(), third.id()];
    first.server().post("/shared/leave", &json!({}));
    for one in [&second, &third] {
        one.until("two", |now| count(now) == 2).await;
    }
    let change = thief.change(2, &format!("machine/{}", thief.id), removed());
    thief.give_raw(&[thief.sign(&change)]);
    second.set("setting/after", json!(1));
    third.until_it_has("setting/after", json!(1)).await;
    assert_eq!([second.id(), third.id()], ids);
    assert_eq!([&second, &third].map(|one| count(&one.shared())), [2, 2]);
}

/// A removed machine goes on filling the others.
#[tokio::test]
async fn a_removed_machine_should_not_fill_the_disk() {
    let first = Machine::new("This Mac");
    let second = Machine::new("hetzner-1");
    second.join(&first, "hetzner-1");
    let mut hacked = Pretend::new(7, &first);
    hacked.join(&first.invite());
    first
        .server()
        .post("/shared/remove", &json!({ "machine": hacked.id }));
    first.until_the_others_know().await;
    let bytes = || -> i64 {
        database(&second)
            .query_row("SELECT sum(length(body)) FROM shared_changes", [], |row| {
                row.get(0)
            })
            .unwrap()
    };
    let before = bytes();
    let mut thief = Pretend::new(7, &second);
    thief.group.clone_from(&hacked.group);
    thief.seen = [(first.id(), 1000)].into();
    let item = format!("machine/{}", first.id());
    for _ in 0..8 {
        let all: Vec<_> = (0..45)
            .map(|_| {
                let mut change = thief.change(thief.number + 1, &item, removed());
                change["padding"] = json!("x".repeat(79_000));
                let change = thief.sign(&change);
                thief.number += 1;
                thief.previous = print_of(change["body"].as_str().unwrap());
                change
            })
            .collect();
        thief.give_raw(&all);
    }
    assert!(bytes() - before < 200_000);
}

/// Only honest programs. The machine that invited the others has an old folder, and the app says
/// that it has to leave. Who came in through the part that is gone can't remove it, because it would
/// be out, too.
#[tokio::test]
async fn removing_a_machine_with_an_old_folder_should_keep_the_group() {
    let mut first = Machine::new("This Mac");
    let mut second = Machine::new("hetzner-1");
    second.join(&first, "hetzner-1");
    until_same(&[&first, &second]).await;
    first.stop();
    let old = tempfile::tempdir().unwrap();
    copy(first.folder.path(), old.path());
    first.start();
    // Invited after the backup.
    let mut third = Machine::new("mac-mini");
    third.join(&first, "mac-mini");
    second.until("three", |now| count(now) == 3).await;
    until_same(&[&first, &second, &third]).await;
    let (first_id, ids) = (first.id(), [second.id(), third.id()]);
    first.stop();
    second.stop();
    third.stop();
    restore(old.path(), first.folder.path());
    first.start();
    first.set("setting/a", json!("after the backup"));
    second.start();
    third.start();
    for one in [&second, &third] {
        let split = |now: &Value| {
            machine_of(now, &first_id)["problem"]
                .to_string()
                .contains("old one")
        };
        one.until("word", split).await;
    }
    let remove = json!({ "machine": first_id });
    let answer = third.server().try_post("/shared/remove", &remove);
    assert_eq!(answer.status, 400);
    assert!(answer.body.contains("Remove it on another computer"));
    second.server().post("/shared/remove", &remove);
    third.until("removal", |now| count(now) == 2).await;
    until_same(&[&second, &third]).await;
    assert_eq!([second.id(), third.id()], ids);
    assert_eq!((count(&second.shared()), count(&third.shared())), (2, 2));
}

fn filled(hacked: &mut Pretend, prefix: &str, count: usize, size: usize) {
    let content = json!("x".repeat(size));
    let mut part = Vec::new();
    for i in 0..count {
        let change = hacked.sign(&hacked.change(
            hacked.number + 1,
            &format!("setting/{prefix}{i}"),
            content.clone(),
        ));
        hacked.number += 1;
        hacked.previous = print_of(change["body"].as_str().unwrap());
        part.push(change);
        if part.len() * (size + 700) > 3_000_000 || i + 1 == count {
            hacked.give(&part);
            part.clear();
        }
    }
}

/// Too much is shared to take all of it along.
#[tokio::test]
async fn leaving_a_full_group_should_work() {
    let mut first = Machine::new("This Mac");
    for number in [7, 8] {
        let mut hacked = Pretend::new(number, &first);
        hacked.join(&first.invite());
        filled(&mut hacked, &format!("{number}-"), 150, 60_000);
    }
    let some = |now: &Value| now["items"].as_array().unwrap().len();
    assert_eq!(some(&first.shared()), 300);
    first.stop();
    let all = tempfile::tempdir().unwrap();
    copy(first.folder.path(), all.path());
    // Without its key, it has to begin a new group, too.
    std::fs::remove_file(first.folder.path().join("machine.key")).unwrap();
    first.start();
    let now = first.shared();
    assert_eq!(count(&now), 1);
    assert!((250..300).contains(&some(&now)), "{}", some(&now));
    first.stop();
    restore(all.path(), first.folder.path());
    first.start();
    first.server().post("/shared/leave", &json!({}));
    let now = first.shared();
    assert_eq!(count(&now), 1);
    assert!((250..300).contains(&some(&now)), "{}", some(&now));
}

/// The same with many small settings: how long everything waits.
#[tokio::test]
async fn leaving_with_many_settings_should_be_fast() {
    let first = Machine::new("This Mac");
    let mut hacked = Pretend::new(7, &first);
    hacked.join(&first.invite());
    filled(&mut hacked, "", 6_000, 10);
    let start = Instant::now();
    first.server().post("/shared/leave", &json!({}));
    assert!(start.elapsed() < Duration::from_secs(5));
}

/// In MB.
#[cfg(target_os = "linux")]
fn memory(machine: &Machine) -> u64 {
    let status = std::fs::read_to_string(format!("/proc/{}/status", machine.server().child.id()));
    let status = status.unwrap();
    let line = status
        .lines()
        .find(|line| line.starts_with("VmRSS"))
        .unwrap();
    line.split_whitespace()
        .nth(1)
        .unwrap()
        .parse::<u64>()
        .unwrap()
        / 1024
}

/// An answer that always has more, and always something new that replaces what came before.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn one_answer_after_another_should_not_use_up_the_memory() {
    let first = Machine::new("This Mac");
    let mut hacked = Pretend::new(7, &first);
    hacked.join(&first.invite());
    let fake = Pretend::new(8, &first);
    hacked.set(
        &format!("machine/{}", fake.id),
        json!({ "name": "fake", "addresses": [] }),
    );
    let before = memory(&first);
    let signer = Pretend {
        key: hacked.key.clone(),
        id: hacked.id.clone(),
        other: first.id(),
        ..Pretend::new(7, &first)
    };
    let (group, item, me) = (
        hacked.group.clone(),
        format!("machine/{}", fake.id),
        hacked.id.clone(),
    );
    let state = Mutex::new((20_000_u64, 0));
    let (told, rounds) = channel();
    let port = between(move |asked| {
        if asked.path == "/machine/challenge" {
            let body = json!({ "machine": me, "challenge": "x" }).to_string();
            return Answered {
                status: 200,
                signature: String::new(),
                body,
            };
        }
        let request: Value = serde_json::from_str(&asked.body).unwrap();
        let mut state = state.lock().unwrap();
        let changes: Vec<_> = (0..45)
            .map(|i| {
                state.0 -= 1;
                let change = json!({
                    "group": group, "machine": me, "number": 100 + i, "previous": "",
                    "seen": { fake.id.clone(): state.0 }, "at": 1, "item": item,
                    "content": { "removed": true },
                });
                let mut text = change.to_string();
                text.push_str(&" ".repeat(9_000));
                json!({ "signature": signed(&signer.key, "ade-change-1\n", &text), "body": text })
            })
            .collect();
        let body = json!({
            "to": signer.other, "nonce": request["nonce"], "group": group,
            "offer": { "have": {}, "splits": {}, "added": {}, "removed": {} },
            "full": [], "changes": changes, "more": true, "removed_by": null,
        })
        .to_string();
        state.1 += 1;
        let _ = told.send(state.1);
        Answered {
            status: 200,
            signature: signed(&signer.key, "ade-answer-1\n", &body),
            body,
        }
    });
    hacked.set(&format!("machine/{}", hacked.id), card("homelab", port));
    while rounds.recv_timeout(Duration::from_secs(20)).unwrap() < 400 {}
    // All of them together have 160 MB, twice.
    let after = memory(&first);
    assert!(after < before + 80, "{before} MB, then {after} MB");
}

/// Two changes with one number that don't follow the one before. Only some machines keep them.
#[tokio::test]
async fn a_strange_proof_should_not_stop_two_honest_machines() {
    let first = Machine::new("This Mac");
    let mut second = Machine::new("hetzner-1");
    second.join(&first, "hetzner-1");
    let mut h = Pretend::new(7, &first);
    h.join(&first.invite());
    until_same(&[&first, &second]).await;
    second.stop();
    let about = json!({ "name": "fake", "addresses": [] });
    let mut g = Pretend::new(8, &first);
    let f = Pretend::new(9, &first);
    g.group.clone_from(&h.group);
    h.set(&format!("machine/{}", g.id), about.clone());
    h.set(&format!("machine/{}", f.id), about);
    let item = format!("machine/{}", f.id);
    g.set("setting/g", json!(1));
    h.previous = "0".repeat(64);
    h.seen.insert(f.id.clone(), 5);
    let one = h.sign(&h.change(3, &item, removed()));
    let other = h.sign(&h.change(3, "setting/h", json!(1)));
    h.give(&[one, other]);
    g.set(&item, removed());
    second.start();
    until_same(&[&first, &second]).await;
    first.set("setting/news", json!(1));
    second.until_it_has("setting/news", json!(1)).await;
    for (one, other) in [(&first, &second), (&second, &first)] {
        let problem = |id: &str| machine_of(&one.shared(), id)["problem"].clone();
        assert_eq!(
            [problem(&other.id()), problem(&h.id)],
            [Value::Null, Value::Null]
        );
    }
}

/// A connection of this machine that stays open.
fn hold(one: &Pretend, port: u16) -> TcpStream {
    let body = one.sync_body(&one.challenge(), &[]);
    let signature = signed(&one.key, "ade-request-1\n/machine/sync\n", &body);
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    let (id, size) = (&one.id, body.len());
    write!(stream, "POST /machine/sync HTTP/1.1\r\nHost: x\r\nade-machine: {id}\r\nade-signature: {signature}\r\nContent-Length: {size}\r\n\r\n{body}").unwrap();
    let mut some = [0; 15];
    stream.read_exact(&mut some).unwrap();
    assert_eq!(&some, b"HTTP/1.1 200 OK");
    stream
}

/// One machine of the group holds every connection of a door.
#[tokio::test]
async fn one_member_should_not_keep_the_others_out() {
    let first = Machine::new("This Mac");
    let second = Machine::new("hetzner-1");
    second.join(&first, "hetzner-1");
    let mut h = Pretend::new(7, &first);
    h.join(&first.invite());
    place(&second, "hetzner-1", second.port);
    let _held: Vec<_> = (0..50).map(|_| hold(&h, first.port)).collect();
    second.set("setting/news", json!(1));
    first.until_it_has("setting/news", json!(1)).await;
}

/// The same after a restart as before, also with changes that are kept for one purpose only.
#[tokio::test]
async fn a_restart_should_change_nothing() {
    let mut first = Machine::new("This Mac");
    let mut h = Pretend::new(7, &first);
    h.join(&first.invite());
    let about = json!({ "name": "fake", "addresses": [] });
    let mut g = Pretend::new(8, &first);
    let f = Pretend::new(9, &first);
    g.group.clone_from(&h.group);
    h.set(&format!("machine/{}", g.id), about.clone());
    h.set(&format!("machine/{}", f.id), about);
    let item = format!("machine/{}", f.id);
    g.set("setting/g", json!(1));
    // One that doesn't follow, and is only kept for what it says about a machine.
    let mut wrong = h.change(3, &item, removed());
    wrong["previous"] = json!("0".repeat(64));
    wrong["seen"][&f.id] = json!(5);
    let wrong = h.sign(&wrong);
    h.give(&[wrong]);
    h.set("setting/h", json!("the right one"));
    // Now another removal is better than that one.
    g.set(&item, removed());
    let look = |one: &Machine| {
        let now = one.shared();
        (
            machine_of(&now, &h.id)["problem"].clone(),
            item_of(&now, "setting/h"),
        )
    };
    let before = look(&first);
    assert_eq!(before, (Value::Null, json!("the right one")));
    first.stop();
    first.start();
    assert_eq!(before, look(&first));
}

/// As in `removing_a_machine_with_an_old_folder_should_keep_the_group`. But the one that came in
/// through the lost part invited a fourth one, and that one gave it another name.
#[tokio::test]
async fn a_machine_with_an_old_folder_should_be_removable() {
    let mut first = Machine::new("This Mac");
    let mut second = Machine::new("hetzner-1");
    second.join(&first, "hetzner-1");
    until_same(&[&first, &second]).await;
    first.stop();
    let old = tempfile::tempdir().unwrap();
    copy(first.folder.path(), old.path());
    first.start();
    let mut third = Machine::new("mac-mini");
    third.join(&first, "mac-mini");
    let mut fourth = Machine::new("homelab");
    fourth.join(&third, "homelab");
    second.until("four", |now| count(now) == 4).await;
    fourth.set(
        &format!("machine/{}", third.id()),
        card("the small one", third.port),
    );
    until_same(&[&first, &second, &third, &fourth]).await;
    let first_id = first.id();
    first.stop();
    restore(old.path(), first.folder.path());
    // Alone, or it could hear what it has forgotten before it writes something else.
    for one in [&mut second, &mut third, &mut fourth] {
        one.stop();
    }
    first.start();
    first.set("setting/a", json!("after the backup"));
    for one in [&mut second, &mut third, &mut fourth] {
        one.start();
    }
    for one in [&second, &third, &fourth] {
        let split = |now: &Value| {
            machine_of(now, &first_id)["problem"]
                .to_string()
                .contains("old one")
        };
        one.until("split", split).await;
    }
    let remove = json!({ "machine": first_id });
    let all = [&second, &third, &fourth];
    let answers = all.map(|one| one.server().try_post("/shared/remove", &remove));
    let answers = answers.map(|one| (one.status, one.body));
    assert!(
        answers.iter().any(|(status, _)| *status == 200),
        "{answers:#?}"
    );
}

/// A hacked machine makes itself impossible to remove, for everybody.
#[tokio::test]
async fn a_hacked_machine_should_be_removable() {
    let first = Machine::new("This Mac");
    let mut h = Pretend::new(7, &first);
    h.join(&first.invite());
    let about = json!({ "name": "fake", "addresses": [] });
    let (mut x, mut f) = (Pretend::new(8, &first), Pretend::new(9, &first));
    for one in [&mut x, &mut f] {
        one.group.clone_from(&h.group);
    }
    let adds = h.sign(&h.change(1, &format!("machine/{}", x.id), about.clone()));
    let other = h.sign(&h.change(1, "setting/h", json!(1)));
    h.give(&[adds, other]);
    x.set(&format!("machine/{}", f.id), about.clone());
    f.set(&format!("machine/{}", x.id), about);
    assert_eq!(count(&first.shared()), 4);
    let remove = json!({ "machine": h.id });
    let answer = first.server().try_post("/shared/remove", &remove);
    assert_eq!(answer.status, 200, "{}", answer.body);
}

/// One machine holds almost all connections, and opens new ones all the time.
#[tokio::test]
async fn one_machine_should_not_keep_the_others_out() {
    let first = Machine::new("This Mac");
    let second = Machine::new("hetzner-1");
    second.join(&first, "hetzner-1");
    let mut hacked = Pretend::new(7, &first);
    hacked.join(&first.invite());
    // So that only the second one asks.
    place(&second, "hetzner-1", 1);
    let moved = |now: &Value| {
        let second = machine_of(now, &second.id());
        second["addresses"].to_string().contains(":1\"")
    };
    first.until("address", moved).await;
    let _held: Vec<_> = (0..49).map(|_| hold(&hacked, first.port)).collect();

    let (end, ended) = channel::<()>();
    let port = first.port;
    let flood = std::thread::spawn(move || {
        let mut last = VecDeque::new();
        let pause = Duration::from_micros(300);
        while ended.recv_timeout(pause) == Err(RecvTimeoutError::Timeout) {
            last.extend(TcpStream::connect(("127.0.0.1", port)));
            if last.len() > 3 {
                last.pop_front();
            }
        }
    });
    second.set("setting/news", json!(1));
    let came = |now: &Value| item_of(now, "setting/news") == json!(1);
    first.until("news", came).await;
    drop(end);
    flood.join().unwrap();
}
