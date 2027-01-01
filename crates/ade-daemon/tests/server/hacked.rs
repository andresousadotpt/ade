//! Shared settings when one machine of the group is hacked, when someone sits on the way, and when an
//! old folder comes back. Most of these are attacks that a security review tried.

use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Barrier, Mutex};

use ed25519_dalek::SigningKey;
use serde_json::{Value, json};

use crate::shared::{
    Machine, Pretend, copy, count, hex, item_of, machine_of, print_of, restore, until_same,
};
use crate::support::{Answer, raw};

pub struct Asked {
    pub path: String,
    pub headers: Vec<(String, String)>,
    pub body: String,
}

impl Asked {
    fn header(&self, name: &str) -> &str {
        let found = self.headers.iter().find(|(other, _)| other == name);
        found.map_or("", |(_, value)| value)
    }

    /// Passes it on as it is.
    fn forward(&self, port: u16) -> Answered {
        let headers = self.headers.iter();
        let headers = headers.filter(|(name, _)| name.starts_with("ade-") || name == "host");
        let headers: Vec<_> = headers.map(|(name, value)| (&**name, &**value)).collect();
        Answered::of(&raw(port, "POST", &self.path, &headers, &self.body))
    }
}

#[derive(Clone)]
pub struct Answered {
    pub status: u16,
    pub signature: String,
    pub body: String,
}

impl Answered {
    fn of(answer: &Answer) -> Self {
        let mut lines = answer.head.lines();
        let signature = lines.find_map(|line| line.strip_prefix("ade-signature: "));
        Self {
            status: answer.status,
            signature: signature.unwrap_or_default().to_owned(),
            body: answer.body.clone(),
        }
    }
}

/// Someone on the way: a port that answers each request with what this gives.
pub fn between(answer: impl Fn(&Asked) -> Answered + Send + Sync + 'static) -> u16 {
    serve_on(TcpListener::bind("127.0.0.1:0").unwrap(), answer)
}

pub fn serve_on(
    listener: TcpListener,
    answer: impl Fn(&Asked) -> Answered + Send + Sync + 'static,
) -> u16 {
    let port = listener.local_addr().unwrap().port();
    let answer = Arc::new(answer);
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let answer = Arc::clone(&answer);
            std::thread::spawn(move || {
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                while let Some(asked) = read(&mut reader) {
                    let Answered {
                        status,
                        signature,
                        body,
                    } = answer(&asked);
                    let length = body.len();
                    let head = format!(
                        "HTTP/1.1 {status} X\r\nade-signature: {signature}\r\ncontent-length: {length}"
                    );
                    if write!(stream, "{head}\r\n\r\n{body}").is_err() {
                        return;
                    }
                }
            });
        }
    });
    port
}

fn read(reader: &mut impl BufRead) -> Option<Asked> {
    let mut line = String::new();
    reader.read_line(&mut line).ok().filter(|&size| size > 0)?;
    let path = line.split(' ').nth(1)?.to_owned();
    let mut headers = Vec::new();
    loop {
        let mut header = String::new();
        reader.read_line(&mut header).ok()?;
        let Some((name, value)) = header.trim_end().split_once(": ") else {
            break;
        };
        headers.push((name.to_lowercase(), value.to_owned()));
    }
    let length = headers.iter().find(|(name, _)| name == "content-length");
    let length = length.map_or(0, |(_, length)| length.parse().unwrap());
    let mut body = vec![0; length];
    reader.read_exact(&mut body).ok()?;
    Some(Asked {
        path,
        headers,
        body: String::from_utf8(body).unwrap(),
    })
}

pub fn card(name: &str, port: u16) -> Value {
    let address = format!("http://127.0.0.1:{port}");
    json!({ "name": name, "addresses": [address] })
}

pub fn place(machine: &Machine, name: &str, port: u16) {
    machine.set(&format!("machine/{}", machine.id()), card(name, port));
}

pub fn database(machine: &Machine) -> rusqlite::Connection {
    rusqlite::Connection::open(machine.folder.path().join("ade.sqlite3")).unwrap()
}

/// Someone has the key of this machine, and talks to the other one.
pub fn with_key_of(machine: &Machine, other: &Machine) -> Pretend {
    let text = std::fs::read_to_string(machine.folder.path().join("machine.key")).unwrap();
    let digits = (0..64).step_by(2).map(|at| &text[at..at + 2]);
    let key: Vec<u8> = digits
        .map(|digits| u8::from_str_radix(digits, 16).unwrap())
        .collect();
    let mut pretend = Pretend::new(1, other);
    pretend.key = SigningKey::from_bytes(&key.try_into().unwrap());
    pretend.id = hex(pretend.key.verifying_key().as_bytes());
    let group = "SELECT id FROM shared_group";
    pretend.group = database(machine)
        .query_row(group, [], |row| row.get(0))
        .unwrap();
    pretend
}

#[tokio::test]
async fn someone_on_the_way_should_not_take_an_invitation() {
    let first = Machine::new("This Mac");
    let second = Machine::new("hetzner-1");
    first.set("setting/private", json!("only for the group"));
    let thief = Pretend::new(66, &first);
    let answers = Arc::new(Mutex::new(Vec::new()));
    let (door, told) = (first.port, Arc::clone(&answers));
    let port = between(move |asked| {
        if asked.path != "/machine/join" {
            return asked.forward(door);
        }
        // The body and its proof are right. Only the name on it is another one.
        let proof = [("ade-proof", asked.header("ade-proof"))];
        let answer = Answered::of(&thief.send("/machine/join", &asked.body, &proof));
        told.lock().unwrap().push(answer.clone());
        answer
    });
    place(&first, "This Mac", port);
    let answer = second.try_join(&first.invite(), "hetzner-1");
    assert_eq!(answer.status, 400, "{}", answer.body);
    let answers = answers.lock().unwrap();
    assert_eq!(answers.len(), 1);
    assert_eq!(answers[0].status, 403);
    assert!(!answers[0].body.contains("only for the group"));
    assert_eq!(count(&first.shared()), 1);
}

#[tokio::test]
async fn an_old_answer_should_be_worth_nothing() {
    let first = Machine::new("This Mac");
    let second = Machine::new("hetzner-1");
    second.join(&first, "hetzner-1");
    // So that the first one can't ask by itself.
    second.set(
        &format!("machine/{}", second.id()),
        json!({ "name": "hetzner-1", "addresses": [] }),
    );
    let without = |now: &Value| machine_of(now, &second.id())["addresses"] == json!([]);
    first.until("no address", without).await;
    let is_old = Arc::new(Mutex::new(false));
    let old = Mutex::new((None::<Answered>, None::<Answered>));
    let (door, repeats) = (first.port, Arc::clone(&is_old));
    let port = between(move |asked| {
        let mut old = old.lock().unwrap();
        let (challenge, reply) = &mut *old;
        let slot = match asked.path.as_str() {
            "/machine/challenge" => challenge,
            _ => reply,
        };
        if *repeats.lock().unwrap() {
            return slot.clone().unwrap();
        }
        let answer = asked.forward(door);
        *slot = Some(answer.clone());
        answer
    });
    place(&first, "This Mac", port);
    // It asks at once when it has something to say.
    second.set("setting/first", json!(1));
    let through = |now: &Value| {
        let first = machine_of(now, &first.id());
        first["addresses"][0] == format!("http://127.0.0.1:{port}") && first["problem"].is_null()
    };
    second.until("way through the other one", through).await;
    second.set("setting/a", json!(1));
    first.until_it_has("setting/a", json!(1)).await;
    second
        .until("answer", |now| machine_of(now, &first.id())["missing"] == 0)
        .await;
    *is_old.lock().unwrap() = true;
    first.set("setting/new", json!("news"));
    second.set("setting/b", json!(1));
    let sees_it = |now: &Value| machine_of(now, &first.id())["problem"].is_string();
    let now = second.until("problem", sees_it).await;
    assert_ne!(machine_of(&now, &first.id())["missing"], 0);
}

#[tokio::test]
async fn a_machine_that_gives_wrong_answers_should_not_be_asked_all_the_time() {
    let first = Machine::new("This Mac");
    let second = Machine::new("hetzner-1");
    second.join(&first, "hetzner-1");
    let asked = Arc::new(AtomicUsize::new(0));
    let (door, count) = (first.port, Arc::clone(&asked));
    let meeting = Arc::new(Barrier::new(2));
    let (at_first, there) = (Mutex::new(true), Arc::clone(&meeting));
    let port = between(move |request| {
        count.fetch_add(1, Ordering::SeqCst);
        if request.path == "/machine/challenge" {
            return request.forward(door);
        }
        if std::mem::take(&mut *at_first.lock().unwrap()) {
            there.wait();
            there.wait();
        }
        let mut answer = request.forward(door);
        answer.signature = "00".repeat(64);
        answer
    });
    place(&first, "This Mac", port);
    // News that comes while it waits for the answer is no reason to ask again.
    meeting.wait();
    second.set("setting/during", json!(1));
    meeting.wait();
    let sees_it = |now: &Value| machine_of(now, &first.id())["problem"].is_string();
    second.until("problem", sees_it).await;
    for i in 0..10 {
        second.set("setting/a", json!(i));
        // The first one asks when it has something to say, and that works.
        first.set("setting/b", json!(i));
        first.until_it_has("setting/a", json!(i)).await;
    }
    // One question, with the one for its challenge.
    assert_eq!(asked.load(Ordering::SeqCst), 2);
    // For another address, it doesn't wait.
    let other = card("This Mac", first.port);
    second.set(&format!("machine/{}", first.id()), other);
    let works = |now: &Value| machine_of(now, &first.id())["problem"].is_null();
    second.until("answer at the other address", works).await;
}

#[tokio::test]
async fn the_first_machine_should_not_be_able_to_take_the_group_away() {
    let [mut first, second, third] = Machine::three().await;
    second.set("setting/theme", json!("dark"));
    third.until_it_has("setting/theme", json!("dark")).await;
    let hacked = with_key_of(&first, &second);
    first.stop();
    let other = hacked.sign(&hacked.change(1, "setting/x", json!(1)));
    hacked.give(&[other]);
    for machine in [&second, &third] {
        assert_eq!(count(&machine.shared()), 3);
        assert_eq!(item_of(&machine.shared(), "setting/theme"), "dark");
    }
    second.set("setting/theme", json!("light"));
    third.until_it_has("setting/theme", json!("light")).await;
}

#[tokio::test]
async fn access_should_need_another_yes_after_it_was_taken_away() {
    let [first, mut second, _third] = Machine::three().await;
    let mut hacked = Pretend::new(7, &first);
    hacked.join(&first.invite());
    second.until("four", |now| count(now) == 4).await;
    let access = format!("access/{}/{}", second.id(), hacked.id);
    let level = |level: &str| json!({ "level": level, "projects": null });
    second.set(&access, level("full"));
    first.until_it_has(&access, level("full")).await;
    // Both changes come in one go.
    second.stop();
    first.set(&access, level("none"));
    let reply = hacked.give(&[]);
    hacked.learn(&reply);
    hacked.set(&access, level("full"));
    second.start();
    let asks = |now: &Value| now["waiting"] != json!([]);
    second.until("question", asks).await;

    // A database that says yes to what was taken away.
    second.set(&access, level("none"));
    first.until_it_has(&access, level("none")).await;
    second.stop();
    let changed = database(&second)
        .execute(
            "UPDATE shared_machines SET allowed = ?2 WHERE id = ?1",
            [&hacked.id, &level("full").to_string()],
        )
        .unwrap();
    assert_eq!(changed, 1);
    second.start();
    assert_eq!(item_of(&second.shared(), &access), level("none"));
    let reply = hacked.give(&[]);
    hacked.learn(&reply);
    hacked.set(&access, level("full"));
    second.until("question", asks).await;
}

#[tokio::test]
async fn nobody_else_should_say_where_a_machine_is() {
    let first = Machine::new("This Mac");
    let second = Machine::new("hetzner-1");
    second.join(&first, "hetzner-1");
    let mut hacked = Pretend::new(7, &first);
    hacked.join(&first.invite());
    second.until("three", |now| count(now) == 3).await;
    for machine in [&first, &second] {
        let item = format!("machine/{}", machine.id());
        let mut wrong = hacked.change(hacked.number + 1, &item, card("owned", 9));
        wrong["at"] = json!(i64::MAX);
        let wrong = hacked.sign(&wrong);
        hacked.give(std::slice::from_ref(&wrong));
        hacked.number += 1;
        hacked.previous = print_of(wrong["body"].as_str().unwrap());
    }
    let owned = |now: &Value| now["machines"].to_string().matches("owned").count() == 2;
    for machine in [&first, &second] {
        let now = machine.until("the wrong names", owned).await;
        for other in [&first, &second] {
            let addresses = &machine_of(&now, &other.id())["addresses"];
            assert_eq!(addresses, &card("", other.port)["addresses"]);
        }
    }
    // The names can be put right.
    first
        .server()
        .post("/shared/remove", &json!({ "machine": hacked.id }));
    for (machine, name) in [(&first, "This Mac"), (&second, "hetzner-1")] {
        place(machine, name, machine.port);
    }
    let right = |now: &Value| {
        ["This Mac", "hetzner-1"].iter().all(|name| {
            let mut machines = now["machines"].as_array().unwrap().iter();
            machines.any(|machine| machine["name"] == *name)
        })
    };
    first.until("right names", right).await;
    second.until("right names", right).await;
    // Another address for another machine counts only here, also after a restart.
    let mut second = second;
    second.set(&format!("machine/{}", first.id()), card("storefront", 9));
    second.stop();
    second.start();
    let seen = second.shared();
    let seen = machine_of(&seen, &first.id());
    assert_eq!(seen["addresses"], card("", 9)["addresses"]);
    let renamed = |now: &Value| machine_of(now, &first.id())["name"] == "storefront";
    first.set("setting/a", json!(1));
    let now = first.until("new name", renamed).await;
    let own = &machine_of(&now, &first.id())["addresses"];
    assert_eq!(own, &card("", first.port)["addresses"]);
}

/// The computer that began the group is stolen and removed, and then removes the others.
#[tokio::test]
async fn a_removed_machine_should_stay_out_whatever_it_does() {
    let [mut first, mut second, mut third] = Machine::three().await;
    until_same(&[&first, &second, &third]).await;
    let (old, second_id) = (first.id(), second.id());
    first.stop();
    third.stop();
    second
        .server()
        .post("/shared/remove", &json!({ "machine": old }));
    second.set("setting/after", json!("after the removal"));
    second.stop();
    first.start();
    first
        .server()
        .post("/shared/remove", &json!({ "machine": second_id }));
    third.start();
    third.until("two", |now| count(now) == 2).await;
    first.stop();
    second.start();
    // Now both are out, and each of them keeps its settings.
    let now = third.until("alone", |now| count(now) == 1).await;
    assert!(now["removedBy"].is_null());
    let now = second
        .until("new start", |now| now["me"] != second_id)
        .await;
    assert_eq!(now["removedBy"], "This Mac");
    assert_eq!(item_of(&now, "setting/after"), "after the removal");
}

#[tokio::test]
async fn one_machine_should_not_fill_the_disk_or_the_group() {
    let first = Machine::new("This Mac");
    let second = Machine::new("hetzner-1");
    second.join(&first, "hetzner-1");
    let mut hacked = Pretend::new(200, &first);
    hacked.join(&first.invite());
    let add = |hacked: &mut Pretend, item: &str, content: Value| {
        let change = hacked.sign(&hacked.change(hacked.number + 1, item, content));
        hacked.number += 1;
        hacked.previous = print_of(change["body"].as_str().unwrap());
        change
    };
    let all: Vec<_> = (0..300)
        .map(|i| add(&mut hacked, "setting/a", json!(i)))
        .collect();
    hacked.give(&all);
    // Another history for each number, from the last one to the first.
    let large = json!("x".repeat(60_000));
    let numbers: Vec<u64> = (1..=300).rev().collect();
    for part in numbers.chunks(50) {
        let other = part.iter();
        let other =
            other.map(|&number| hacked.sign(&hacked.change(number, "setting/b", large.clone())));
        hacked.give(&other.collect::<Vec<_>>());
    }
    let size = "SELECT sum(length(body)) FROM shared_changes";
    let bytes: i64 = database(&first)
        .query_row(size, [], |row| row.get(0))
        .unwrap();
    assert!(bytes < 200_000, "{bytes}");

    // More machines than a group can have, and each one says something.
    let mut hacked = Pretend::new(201, &first);
    hacked.join(&first.invite());
    let fakes: Vec<_> = (1..=80).map(|i| Pretend::new(i, &first)).collect();
    let about = json!({ "name": "fake", "addresses": [] });
    let adds = fakes
        .iter()
        .map(|fake| add(&mut hacked, &format!("machine/{}", fake.id), about.clone()));
    let adds: Vec<_> = adds.collect();
    let says = fakes.into_iter().map(|mut fake| {
        fake.group.clone_from(&hacked.group);
        fake.seen.clone_from(&hacked.seen);
        fake.sign(&fake.change(1, "setting/fake", json!(1)))
    });
    let says: Vec<_> = says.collect();
    hacked.give(&adds);
    hacked.give(&says);
    // The two that are real still have the same, and say so.
    first.set("setting/first", json!(1));
    second.until_it_has("setting/first", json!(1)).await;
    second.set("setting/second", json!(1));
    first.until_it_has("setting/second", json!(1)).await;
    until_same(&[&first, &second]).await;
    for (one, other) in [(&first, &second), (&second, &first)] {
        let fine = |now: &Value| {
            let other = machine_of(now, &other.id());
            other["problem"].is_null() && other["missing"] == 0
        };
        one.until("copy without a problem", fine).await;
    }
}

/// Only honest programs: a backup from before an invitation is put back.
#[tokio::test]
async fn an_old_folder_should_not_part_the_others() {
    let [mut first, mut second, mut third] = Machine::three().await;
    until_same(&[&first, &second, &third]).await;
    second.stop();
    let old = tempfile::tempdir().unwrap();
    copy(second.folder.path(), old.path());
    second.start();
    third.stop();
    let mut fourth = Machine::new("homelab");
    fourth.join(&second, "homelab");
    let (second_id, fourth_id) = (second.id(), fourth.id());
    fourth.set("setting/fourth", json!("by the fourth"));
    let text = json!("by the fourth");
    first.until_it_has("setting/fourth", text.clone()).await;
    first.set("setting/first", json!("by the first"));
    until_same(&[&first, &second, &fourth]).await;
    first.stop();
    fourth.stop();
    second.stop();
    restore(old.path(), second.folder.path());
    second.start();
    second.set("setting/second", json!("after the backup"));
    third.start();
    let after = json!("after the backup");
    third.until_it_has("setting/second", after).await;
    first.start();
    fourth.start();
    // The one that was invited in the lost time is still there, and the others still agree.
    first.set("setting/later", json!(1));
    for machine in [&third, &fourth] {
        machine.until_it_has("setting/later", json!(1)).await;
        machine.until_it_has("setting/fourth", text.clone()).await;
    }
    until_same(&[&first, &third, &fourth]).await;
    assert_eq!(count(&first.shared()), 4);
    // And it stays when the one that invited it is removed.
    first
        .server()
        .post("/shared/remove", &json!({ "machine": second_id }));
    third.until("three", |now| count(now) == 3).await;
    fourth.until("three", |now| count(now) == 3).await;
    assert_eq!(fourth.id(), fourth_id);
    until_same(&[&first, &third, &fourth]).await;
}
