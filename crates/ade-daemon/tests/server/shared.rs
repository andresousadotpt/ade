//! Settings that several servers share. `docs/shared-settings.md` is the contract. Here are real
//! servers, each with its own data folder and its own port for the others, and a pretend machine
//! that signs by hand what it likes.

use std::collections::BTreeMap;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::time::{Duration, Instant};

use base64::Engine;
use base64::prelude::BASE64_URL_SAFE_NO_PAD;
use ed25519_dalek::{Signer, SigningKey};
use hmac::{Hmac, KeyInit, Mac};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tempfile::TempDir;

use crate::support::{Answer, Server, TOKEN, lasting_port, raw};

const PATIENCE: Duration = Duration::from_secs(20);

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// A server with its folder. It can be off.
pub struct Machine {
    pub folder: TempDir,
    server: Option<Server>,
    /// For the other machines.
    pub port: u16,
}

impl Machine {
    /// On, with a name and an address, and alone.
    pub fn new(name: &str) -> Self {
        let mut machine = Self {
            folder: tempfile::tempdir().unwrap(),
            server: None,
            port: 0,
        };
        machine.start();
        let me = machine.id();
        let address = format!("http://127.0.0.1:{}", machine.port);
        let about = json!({ "name": name, "addresses": [address] });
        machine.set(&format!("machine/{me}"), about);
        machine
    }

    /// Three that share their settings.
    pub async fn three() -> [Self; 3] {
        let all = ["This Mac", "hetzner-1", "mac-mini"].map(Self::new);
        all[1].join(&all[0], "hetzner-1");
        // Not through the first one, so that the news has to travel.
        all[2].join(&all[1], "mac-mini");
        for machine in &all {
            machine.until("three machines", |now| count(now) == 3).await;
        }
        all
    }

    pub fn start(&mut self) {
        self.start_with(&[]);
    }

    pub fn start_with(&mut self, more: &[&str]) {
        if self.port == 0 {
            self.port = lasting_port();
        }
        let port = self.port.to_string();
        let flags = [&["--machine-port", &port], more].concat();
        let server = Server::start_with(self.folder.path(), &flags, Some(TOKEN));
        self.port = server.ready["machinePort"].as_u64().unwrap() as u16;
        self.server = Some(server);
    }

    /// In the place of a server: a computer that only controls others.
    pub fn start_as_client(&mut self) {
        self.server = None;
        let server = Server::start_with(self.folder.path(), &["--client"], Some(TOKEN));
        self.server = Some(server);
    }

    pub fn stop(&mut self) {
        self.server = None;
    }

    pub fn server(&self) -> &Server {
        self.server.as_ref().expect("this one is off")
    }

    pub fn shared(&self) -> Value {
        let answer = self.server().get("/shared");
        assert_eq!(answer.status, 200, "{}", answer.body);
        answer.json()
    }

    pub fn id(&self) -> String {
        self.shared()["me"].as_str().unwrap().to_owned()
    }

    pub fn try_set(&self, item: &str, content: Value) -> Answer {
        let body = json!({ "item": item, "content": content });
        self.server().try_post("/shared/items", &body)
    }

    pub fn set(&self, item: &str, content: Value) {
        let answer = self.try_set(item, content);
        assert_eq!(answer.status, 200, "{}", answer.body);
    }

    pub fn invite(&self) -> String {
        let made = self.server().post("/shared/invite", &json!({})).json();
        made["invitation"].as_str().unwrap().to_owned()
    }

    pub fn try_join(&self, invitation: &str, name: &str) -> Answer {
        let body = json!({ "invitation": invitation, "name": name });
        self.server().try_post("/shared/join", &body)
    }

    pub fn join(&self, other: &Self, name: &str) {
        let answer = self.try_join(&other.invite(), name);
        assert_eq!(answer.status, 200, "{}", answer.body);
    }

    /// Waits until the shared settings on this machine are like this.
    pub async fn until(&self, what: &str, is_so: impl Fn(&Value) -> bool) -> Value {
        let end = Instant::now() + PATIENCE;
        loop {
            let now = self.shared();
            if is_so(&now) {
                return now;
            }
            assert!(Instant::now() < end, "no {what}: {now:#}");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    /// Until every other one has all changes. Their number of machines can be right before that.
    pub async fn until_the_others_know(&self) {
        let know = |now: &Value| {
            let mut all = now["machines"].as_array().unwrap().iter();
            all.all(|one| one["id"] == now["me"] || one["missing"] == 0)
        };
        self.until("machines that know everything", know).await;
    }

    pub async fn until_it_has(&self, item: &str, content: Value) {
        let has = |now: &Value| item_of(now, item) == content;
        self.until(&format!("{item} = {content}"), has).await;
    }
}

pub fn count(shared: &Value) -> usize {
    shared["machines"].as_array().unwrap().len()
}

pub fn item_of(shared: &Value, name: &str) -> Value {
    let mut items = shared["items"].as_array().unwrap().iter();
    let item = items.find(|item| item["item"] == name);
    item.map_or(Value::Null, |item| item["content"].clone())
}

pub fn machine_of<'a>(shared: &'a Value, id: &str) -> &'a Value {
    let mut machines = shared["machines"].as_array().unwrap().iter();
    machines.find(|machine| machine["id"] == id).unwrap()
}

/// What has to be the same everywhere: the settings with their history, and the machines.
fn state(shared: &Value) -> Value {
    let about = |machine: &Value| {
        let parts = ["name", "addresses", "lastChange"].map(|part| machine[part].clone());
        (machine["id"].as_str().unwrap().to_owned(), parts)
    };
    let machines = shared["machines"].as_array().unwrap().iter().map(about);
    let machines: BTreeMap<_, _> = machines.collect();
    json!({ "items": shared["items"], "machines": machines })
}

pub async fn until_same(machines: &[&Machine]) -> Value {
    let end = Instant::now() + PATIENCE;
    loop {
        let states: Vec<_> = machines.iter().map(|one| state(&one.shared())).collect();
        if states.iter().all(|one| *one == states[0]) {
            return states[0].clone();
        }
        assert!(Instant::now() < end, "not the same: {states:#?}");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

#[tokio::test]
async fn a_server_should_say_which_settings_another_one_has_not_got() {
    let [first, mut second] = ["first", "second"].map(Machine::new);
    second.join(&first, "second");
    first.until_the_others_know().await;
    let id = second.id();
    let behind = || machine_of(&first.shared(), &id)["behind"].clone();
    assert_eq!(behind(), json!([]));
    second.stop();
    // Each once, whatever was in it.
    first.set("setting/theme", json!("dark"));
    first.set("setting/theme", json!("light"));
    first.set("setting/edits", json!("never"));
    assert_eq!(behind(), json!(["setting/edits", "setting/theme"]));
    second.start();
    first.until_the_others_know().await;
    assert_eq!(behind(), json!([]));
}

#[tokio::test]
async fn servers_should_reach_the_same_state_after_changes_while_some_were_off() {
    let [mut first, mut second, mut third] = Machine::three().await;
    first.set("setting/theme", json!("dark"));
    for machine in [&second, &third] {
        machine.until_it_has("setting/theme", json!("dark")).await;
    }
    // The third one alone.
    first.stop();
    second.stop();
    third.set("setting/theme", json!("light"));
    third.set("setting/only-third", json!({ "deep": [1, 2] }));
    third.stop();
    // The others, without knowing that. The first one goes off and on in between.
    first.start();
    first.set("setting/only-first", json!(1));
    first.stop();
    second.start();
    second.set("setting/theme", json!("blue"));
    first.start();
    until_same(&[&first, &second]).await;
    assert_eq!(item_of(&second.shared(), "setting/only-first"), json!(1));
    assert_eq!(item_of(&first.shared(), "setting/only-third"), Value::Null);
    third.start();
    first
        .until_it_has("setting/only-third", json!({ "deep": [1, 2] }))
        .await;
    let now = until_same(&[&first, &second, &third]).await;
    // The later one won, and the other one is still there to see.
    let items = now["items"].as_array().unwrap();
    let theme = items.iter().find(|item| item["item"] == "setting/theme");
    let theme = theme.unwrap();
    assert_eq!(theme["content"], "blue");
    assert_eq!(theme["others"][0]["content"], "light");
    assert_eq!(theme["others"][0]["by"], third.id());
    // Each one knows that the others have everything.
    for machine in [&first, &second, &third] {
        let all_there = |now: &Value| {
            let mut machines = now["machines"].as_array().unwrap().iter();
            machines.all(|one| one["id"] == now["me"] || one["missing"] == 0)
        };
        machine.until("machine that has all", all_there).await;
    }
    // Saying it once more ends the clash.
    third.set("setting/theme", json!("blue"));
    for machine in [&first, &second, &third] {
        let settled = |now: &Value| {
            let mut items = now["items"].as_array().unwrap().iter();
            items.all(|item| item["others"] == json!([]))
        };
        machine.until("end of the clash", settled).await;
    }
}

#[tokio::test]
async fn any_server_should_be_deleted_without_losing_a_setting() {
    for gone in 0..3 {
        let all = Machine::three().await;
        let names = ["setting/one", "setting/two", "setting/three"];
        for (machine, name) in all.iter().zip(names) {
            machine.set(name, json!(name));
        }
        for machine in &all {
            for name in names {
                machine.until_it_has(name, json!(name)).await;
            }
        }
        let id = all[gone].id();
        let mut left = Vec::from(all);
        // With its folder.
        drop(left.remove(gone));
        let body = json!({ "machine": id });
        left[0].server().post("/shared/remove", &body);
        left[1].until("two machines", |now| count(now) == 2).await;
        for machine in &mut left {
            machine.stop();
            machine.start();
            for name in names {
                assert_eq!(item_of(&machine.shared(), name), name);
            }
        }
        // And they still work together.
        left[1].set("setting/later", json!(true));
        left[0].until_it_has("setting/later", json!(true)).await;
    }
}

#[tokio::test]
async fn access_should_wait_for_a_yes_on_the_machine_that_is_opened_up() {
    let [first, second, _third] = Machine::three().await;
    let (from, target) = (first.id(), second.id());
    let access = format!("access/{target}/{from}");
    let level = |level: &str| json!({ "level": level, "projects": null });
    // The first one gives itself everything on the second one.
    first.set(&access, level("full"));
    let asks = |now: &Value| now["waiting"] != json!([]);
    let waits = second.until("question", asks).await["waiting"].clone();
    let expected = json!({
        "from": from, "level": "full", "projects": null, "now": level("none"), "by": from,
    });
    assert_eq!(waits, json!([expected]));
    assert_eq!(first.shared()["waiting"], json!([]));
    // A yes to less.
    second.set(&access, level("ask"));
    assert_eq!(second.shared()["waiting"], json!([]));
    first.until_it_has(&access, level("ask")).await;
    // More of it waits again, and says what there is already.
    first.set(&access, level("full"));
    let waits = second.until("second question", asks).await["waiting"].clone();
    assert_eq!(waits[0]["now"], level("ask"));
    // The same content again is the yes.
    second.set(&access, level("full"));
    assert_eq!(second.shared()["waiting"], json!([]));
    // Less counts at once, and from then on more needs another yes.
    first.set(&access, level("none"));
    second.until_it_has(&access, level("none")).await;
    first.set(&access, level("ask"));
    let waits = second.until("third question", asks).await["waiting"].clone();
    assert_eq!(waits[0]["now"], level("none"));
    // Nobody opens up a machine that isn't there.
    let stranger = format!("access/{}/{from}", "0".repeat(64));
    for (item, content) in [
        (stranger, level("ask")),
        (format!("access/{from}/{from}"), level("ask")),
        (access.clone(), level("everything")),
        (access.clone(), json!({ "level": "ask" })),
        (
            access,
            json!({ "level": "ask", "projects": [{ "id": "x", "name": "x" }] }),
        ),
    ] {
        assert_eq!(first.try_set(&item, content).status, 400, "{item}");
    }
}

#[tokio::test]
async fn a_removed_server_should_find_out_and_start_again_alone() {
    let [first, mut second, mut third] = Machine::three().await;
    first.set("setting/theme", json!("dark"));
    second.until_it_has("setting/theme", json!("dark")).await;
    third.until_it_has("setting/theme", json!("dark")).await;
    let old = second.id();
    second.stop();
    first
        .server()
        .post("/shared/remove", &json!({ "machine": old }));
    third.until("two machines", |now| count(now) == 2).await;
    second.start();
    // It asks the others, and one of them says so.
    let now = second.until("new start", |now| now["me"] != old).await;
    assert_eq!(now["removedBy"], "This Mac");
    assert_eq!(count(&now), 1);
    assert_eq!(now["machines"][0]["name"], "hetzner-1");
    assert_eq!(item_of(&now, "setting/theme"), "dark");
    // What it does now stays with it.
    second.set("setting/theme", json!("red"));
    first.set("setting/after", json!(1));
    third.until_it_has("setting/after", json!(1)).await;
    assert_eq!(item_of(&first.shared(), "setting/theme"), "dark");
    assert_eq!(item_of(&second.shared(), "setting/after"), Value::Null);
    // It can join again, with its new key.
    second.join(&third, "hetzner-1");
    first.until("three machines", |now| count(now) == 3).await;
    assert_eq!(item_of(&second.shared(), "setting/theme"), "dark");
    assert_eq!(second.shared()["removedBy"], Value::Null);
    // Leaving tells the others.
    let left = third.id();
    third.server().post("/shared/leave", &json!({}));
    let now = third.shared();
    assert_ne!(now["me"], left);
    assert_eq!((count(&now), &now["removedBy"]), (1, &Value::Null));
    assert_eq!(item_of(&now, "setting/after"), json!(1));
    for machine in [&first, &second] {
        machine.until("two machines", |now| count(now) == 2).await;
    }
    // The new key and the new group are still there after a restart.
    let me = now["me"].clone();
    third.stop();
    third.start();
    assert_eq!(third.shared()["me"], me);
}

#[tokio::test]
async fn an_invitation_should_work_once_and_only_for_a_server_that_is_alone() {
    let [first, second, third] = ["This Mac", "hetzner-1", "mac-mini"].map(Machine::new);
    let replaced = first.invite();
    let invitation = first.invite();
    assert_eq!(second.try_join(&replaced, "hetzner-1").status, 400);
    for wrong in ["", "hello", "ade-invitation-1.", "ade-invitation-1.e30"] {
        assert_eq!(second.try_join(wrong, "hetzner-1").status, 400);
    }
    // None of these used it up.
    second.set("setting/theme", json!("light"));
    second.set("setting/mine", json!("kept"));
    first.set("setting/theme", json!("dark"));
    assert_eq!(second.try_join(&invitation, "hetzner-1").status, 200);
    let again = third.try_join(&invitation, "mac-mini");
    assert_eq!(again.status, 400);
    assert!(again.body.contains("It works once"), "{}", again.body);
    // The group had a theme. What it didn't have came along.
    assert_eq!(item_of(&second.shared(), "setting/theme"), "dark");
    first.until_it_has("setting/mine", json!("kept")).await;
    // One that is in a group has to leave it first. Its own invitation is of no use either.
    let other = third.invite();
    let answer = second.try_join(&other, "hetzner-1");
    assert_eq!(answer.status, 400);
    assert!(answer.body.contains("Leave that group first"));
    assert_eq!(third.try_join(&other, "mac-mini").status, 400);
    // After a restart, an invitation is gone.
    let old = first.invite();
    let mut first = first;
    first.stop();
    first.start();
    assert_eq!(third.try_join(&old, "mac-mini").status, 400);
    // Without an address or without a door, there is nothing to invite to.
    first.set(
        &format!("machine/{}", first.id()),
        json!({ "name": "This Mac", "addresses": [] }),
    );
    let answer = first.server().try_post("/shared/invite", &json!({}));
    assert_eq!(answer.status, 409);
    let folder = tempfile::tempdir().unwrap();
    let closed = Server::start(folder.path());
    assert!(closed.ready.get("machinePort").is_none());
    assert_eq!(closed.try_post("/shared/invite", &json!({})).status, 409);
}

pub fn copy(from: &Path, to: &Path) {
    for file in std::fs::read_dir(from).unwrap() {
        let file = file.unwrap();
        if file.file_type().unwrap().is_file() {
            std::fs::copy(file.path(), to.join(file.file_name())).unwrap();
        }
    }
}

/// Puts an old folder in the place of this one. Nothing newer may stay, such as the latest pages of
/// the database.
pub fn restore(from: &Path, to: &Path) {
    for file in std::fs::read_dir(to).unwrap() {
        let file = file.unwrap();
        if file.file_type().unwrap().is_file() {
            std::fs::remove_file(file.path()).unwrap();
        }
    }
    copy(from, to);
}

#[tokio::test]
async fn an_old_copy_of_a_data_folder_should_not_speak_for_its_machine() {
    let [mut first, mut second, mut third] = Machine::three().await;
    let id = second.id();
    let key = second.folder.path().join("machine.key");
    let mode = std::fs::metadata(&key).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
    second.set("setting/theme", json!("dark"));
    first.until_it_has("setting/theme", json!("dark")).await;
    second.stop();
    let old = tempfile::tempdir().unwrap();
    copy(second.folder.path(), old.path());
    second.start();
    second.set("setting/theme", json!("light"));
    first.until_it_has("setting/theme", json!("light")).await;
    third.until_it_has("setting/theme", json!("light")).await;
    // The old folder comes back, and the same number gets another change while nobody is there.
    second.stop();
    restore(old.path(), second.folder.path());
    first.stop();
    third.stop();
    second.start();
    second.set("setting/theme", json!("red"));
    first.start();
    third.start();
    // Everybody sees it, and agrees that neither of the two counts.
    for machine in [&first, &second, &third] {
        let told = |now: &Value| machine_of(now, &id)["problem"].is_string();
        machine.until("word about the copy", told).await;
        machine.until_it_has("setting/theme", json!("dark")).await;
    }
    let refused = second.try_set("setting/theme", json!("red"));
    assert_eq!(refused.status, 400);
    assert!(refused.body.contains("is a copy"), "{}", refused.body);
    // With a new key, it can work again.
    second.server().post("/shared/leave", &json!({}));
    first
        .server()
        .post("/shared/remove", &json!({ "machine": id }));
    second.join(&first, "hetzner-1");
    second.set("setting/theme", json!("red"));
    third.until_it_has("setting/theme", json!("red")).await;

    // A database without its key is a copy, too. It keeps the settings, and nothing else.
    let id = third.id();
    third.stop();
    std::fs::remove_file(third.folder.path().join("machine.key")).unwrap();
    third.start();
    let now = third.shared();
    assert_ne!(now["me"], id);
    assert_eq!(count(&now), 1);
    assert_eq!(item_of(&now, "setting/theme"), "red");
}

// ---- The pretend machine ----

/// What the pretend machine puts in each request, and wants to see in the answer.
pub const NONCE: &str = "a text of this request";

/// Speaks to the door of a server with its own key, and can do everything wrong.
pub struct Pretend {
    pub key: SigningKey,
    pub id: String,
    /// The door that it talks to, and the machine behind it.
    pub port: u16,
    pub other: String,
    pub group: String,
    /// Its own last change.
    pub number: u64,
    pub previous: String,
    /// What it knows of the others.
    pub seen: BTreeMap<String, u64>,
}

pub fn signed(key: &SigningKey, purpose: &str, body: &str) -> String {
    hex(&key.sign(format!("{purpose}{body}").as_bytes()).to_bytes())
}

pub fn print_of(body: &str) -> String {
    hex(&Sha256::digest(body.as_bytes()))
}

impl Pretend {
    pub fn new(number: u8, other: &Machine) -> Self {
        let key = SigningKey::from_bytes(&[number; 32]);
        Self {
            id: hex(key.verifying_key().as_bytes()),
            key,
            port: other.port,
            other: other.id(),
            group: String::new(),
            number: 0,
            previous: String::new(),
            seen: BTreeMap::new(),
        }
    }

    pub fn challenge(&self) -> String {
        let answer = raw(self.port, "POST", "/machine/challenge", &[], "");
        let given = answer.json();
        assert_eq!(given["machine"], self.other);
        given["challenge"].as_str().unwrap().to_owned()
    }

    /// Sends a body with these headers and the right ones, apart from those that are given.
    pub fn send(&self, path: &str, body: &str, more: &[(&str, &str)]) -> Answer {
        let signature = signed(&self.key, &format!("ade-request-1\n{path}\n"), body);
        let mut headers = vec![("Host", "elsewhere")];
        for (name, value) in [("ade-machine", &self.id), ("ade-signature", &signature)] {
            if !more.iter().any(|(other, _)| *other == name) {
                headers.push((name, value));
            }
        }
        headers.extend(more);
        raw(self.port, "POST", path, &headers, body)
    }

    /// The answer, when its signature is right and it is for this request.
    pub fn read(&self, answer: &Answer) -> Value {
        assert_eq!(answer.status, 200, "{}", answer.body);
        let mut lines = answer.head.lines();
        let signature = lines.find_map(|line| line.strip_prefix("ade-signature: "));
        let signature = (0..128).step_by(2).map(|at| {
            let digits = &signature.unwrap()[at..at + 2];
            u8::from_str_radix(digits, 16).unwrap()
        });
        let signature: Vec<u8> = signature.collect();
        let id = (0..64).step_by(2);
        let id = id.map(|at| u8::from_str_radix(&self.other[at..at + 2], 16).unwrap());
        let id: Vec<u8> = id.collect();
        let key = ed25519_dalek::VerifyingKey::from_bytes(&id.try_into().unwrap()).unwrap();
        let signature = ed25519_dalek::Signature::from_slice(&signature).unwrap();
        let text = format!("ade-answer-1\n{}", answer.body);
        key.verify_strict(text.as_bytes(), &signature).unwrap();
        let reply = answer.json();
        assert_eq!(
            (&reply["to"], &reply["nonce"]),
            (&json!(self.id), &json!(NONCE))
        );
        reply
    }

    fn join_body(&self, challenge: &str) -> String {
        json!({
            "to": self.other, "from": self.id, "challenge": challenge, "nonce": NONCE,
            "name": "homelab", "addresses": [],
        })
        .to_string()
    }

    pub fn join(&mut self, invitation: &str) {
        let challenge = self.challenge();
        let body = self.join_body(&challenge);
        let proof = proof_of(invitation, &body);
        let answer = self.send("/machine/join", &body, &[("ade-proof", &proof)]);
        let reply = self.read(&answer);
        self.group = reply["group"].as_str().unwrap().to_owned();
        self.learn(&reply);
    }

    pub fn learn(&mut self, reply: &Value) {
        for (id, numbers) in reply["offer"]["have"].as_object().unwrap() {
            if *id != self.id {
                self.seen
                    .insert(id.clone(), numbers[0][0].as_u64().unwrap());
            }
        }
    }

    pub fn change(&self, number: u64, item: &str, content: Value) -> Value {
        json!({
            "group": self.group, "machine": self.id, "number": number,
            "previous": self.previous, "seen": self.seen, "at": 1_700_000_000_000_i64,
            "item": item, "content": content,
        })
    }

    pub fn sign(&self, change: &Value) -> Value {
        let body = change.to_string();
        json!({ "signature": signed(&self.key, "ade-change-1\n", &body), "body": body })
    }

    pub fn sync_body(&self, challenge: &str, changes: &[Value]) -> String {
        json!({
            "to": self.other, "challenge": challenge, "nonce": NONCE, "group": self.group,
            "offer": { "have": {}, "splits": {}, "added": {}, "removed": {} },
            "full": [], "changes": changes,
        })
        .to_string()
    }

    /// Gives these changes, and returns the answer.
    pub fn give(&self, changes: &[Value]) -> Value {
        let challenge = self.challenge();
        let body = self.sync_body(&challenge, changes);
        self.read(&self.send("/machine/sync", &body, &[]))
    }

    pub fn give_raw(&self, changes: &[Value]) -> Answer {
        let body = self.sync_body(&self.challenge(), changes);
        self.send("/machine/sync", &body, &[])
    }

    /// Makes a right change, and gives it.
    pub fn set(&mut self, item: &str, content: Value) -> Value {
        let change = self.sign(&self.change(self.number + 1, item, content));
        self.give(std::slice::from_ref(&change));
        self.number += 1;
        self.previous = print_of(change["body"].as_str().unwrap());
        change
    }
}

fn proof_of(invitation: &str, body: &str) -> String {
    let ticket = invitation.strip_prefix("ade-invitation-1.").unwrap();
    let ticket = BASE64_URL_SAFE_NO_PAD.decode(ticket).unwrap();
    let ticket: Value = serde_json::from_slice(&ticket).unwrap();
    let secret = ticket["secret"].as_str().unwrap();
    let mut proof = Hmac::<Sha256>::new_from_slice(secret.as_bytes()).unwrap();
    proof.update(format!("ade-join-1\n{body}").as_bytes());
    hex(&proof.finalize().into_bytes())
}

#[tokio::test]
async fn wrong_changes_should_be_refused() {
    let server = Machine::new("This Mac");
    let mut pretend = Pretend::new(7, &server);
    pretend.join(&server.invite());
    let first = pretend.set("setting/theme", json!("dark"));
    assert_eq!(item_of(&server.shared(), "setting/theme"), "dark");
    let second = pretend.set("setting/theme", json!("light"));
    let before = server.shared()["items"].clone();
    assert_eq!(item_of(&server.shared(), "setting/theme"), "light");

    let next = |content: &str| pretend.change(3, "setting/theme", json!(content));
    // One byte of the text, and one of the signature.
    let mut changed = pretend.sign(&next("rot"));
    let text = changed["body"].as_str().unwrap().replace("rot", "red");
    changed["body"] = json!(text);
    let mut signature = pretend.sign(&next("red"));
    let old = signature["signature"].as_str().unwrap().to_owned();
    let other = if old.starts_with('0') { "1" } else { "0" };
    signature["signature"] = json!(format!("{other}{}", &old[1..]));
    // Signed by another key, in the name of this machine and in the name of the server.
    let thief = Pretend::new(8, &server);
    let other_key = thief.sign(&next("red"));
    let mut as_server = next("red");
    as_server["machine"] = json!(server.id());
    let as_server = thief.sign(&as_server);
    // A number left out, and another group.
    let gap = pretend.sign(&pretend.change(4, "setting/theme", json!("red")));
    let mut elsewhere = next("red");
    elsewhere["group"] = json!("0".repeat(64));
    let elsewhere = pretend.sign(&elsewhere);
    // It doesn't follow the one before it.
    let mut broken = next("red");
    broken["previous"] = json!(print_of("something else"));
    let broken = pretend.sign(&broken);
    // By a machine that nobody added.
    let mut stranger = Pretend::new(9, &server);
    stranger.group.clone_from(&pretend.group);
    stranger.seen.clone_from(&pretend.seen);
    let stranger = stranger.sign(&stranger.change(1, "setting/theme", json!("red")));
    for wrong in [
        changed, signature, other_key, as_server, gap, elsewhere, broken, stranger,
        // Old ones once more.
        first, second,
    ] {
        pretend.give(std::slice::from_ref(&wrong));
        assert_eq!(server.shared()["items"], before, "{wrong}");
    }
    // None of them stands in the way of a right one.
    pretend.set("setting/theme", json!("green"));
    assert_eq!(item_of(&server.shared(), "setting/theme"), "green");

    // After it is removed, nothing of it counts, and it gets nothing but the name of who did it.
    let body = json!({ "machine": pretend.id });
    server.server().post("/shared/remove", &body);
    let later = pretend.sign(&pretend.change(4, "setting/theme", json!("red")));
    let reply = pretend.give(&[later]);
    assert_eq!(reply["removed_by"], "This Mac");
    assert_eq!(
        (&reply["changes"], &reply["group"]),
        (&json!([]), &json!(""))
    );
    let nothing = json!({ "have": {}, "splits": {}, "added": {}, "removed": {} });
    assert_eq!(reply["offer"], nothing);
    assert_eq!(item_of(&server.shared(), "setting/theme"), "green");
    // Its key can't come back, not even with an invitation.
    let invitation = server.invite();
    let challenge = pretend.challenge();
    let body = pretend.join_body(&challenge);
    let proof = proof_of(&invitation, &body);
    let answer = pretend.send("/machine/join", &body, &[("ade-proof", &proof)]);
    assert_eq!(answer.status, 400);
    assert_eq!(count(&server.shared()), 1);
}

#[tokio::test]
async fn the_door_should_only_answer_machines_of_the_group() {
    let server = Machine::new("This Mac");
    let mut pretend = Pretend::new(7, &server);
    // Before it was let in.
    let challenge = pretend.challenge();
    let body = pretend.sync_body(&challenge, &[]);
    assert_eq!(pretend.send("/machine/sync", &body, &[]).status, 403);
    // A proof for another invitation, none at all, and one for another text.
    let invitation = server.invite();
    let body = pretend.join_body(&challenge);
    let wrong = proof_of(&invitation, "another text");
    for proofs in [
        &[][..],
        &[("ade-proof", "00")],
        &[("ade-proof", wrong.as_str())],
    ] {
        assert_eq!(pretend.send("/machine/join", &body, proofs).status, 403);
    }
    assert_eq!(count(&server.shared()), 1);
    pretend.join(&invitation);
    assert_eq!(count(&server.shared()), 2);

    // A copy of a request.
    let challenge = pretend.challenge();
    let body = pretend.sync_body(&challenge, &[]);
    assert_eq!(pretend.send("/machine/sync", &body, &[]).status, 200);
    assert_eq!(pretend.send("/machine/sync", &body, &[]).status, 401);
    // One that was meant for another machine.
    let challenge = pretend.challenge();
    let mut elsewhere: Value = serde_json::from_str(&pretend.sync_body(&challenge, &[])).unwrap();
    elsewhere["to"] = json!(pretend.id);
    let answer = pretend.send("/machine/sync", &elsewhere.to_string(), &[]);
    assert_eq!(answer.status, 401);
    // Another group, a wrong signature, one that is for something else, and a stranger.
    let body = pretend.sync_body(&challenge, &[]);
    let other_group = body.replace(&pretend.group, &"0".repeat(64));
    assert_eq!(pretend.send("/machine/sync", &other_group, &[]).status, 403);
    let body = pretend.sync_body(&pretend.challenge(), &[]);
    let thief = Pretend::new(8, &server);
    let by_thief = signed(&thief.key, "ade-request-1\n/machine/sync\n", &body);
    // Otherwise a request to copy would also get a pass.
    let for_pass = signed(&pretend.key, "ade-request-1\n/machine/pass\n", &body);
    let for_change = signed(&pretend.key, "ade-change-1\n", &body);
    for signature in ["", "00", &by_thief, &for_change, &for_pass] {
        let answer = pretend.send("/machine/sync", &body, &[("ade-signature", signature)]);
        assert_eq!(answer.status, 403);
    }
    assert_eq!(thief.send("/machine/sync", &body, &[]).status, 403);
    // The right one still works. But not from a web page.
    for origin in ["https://example.com", "null", "http://127.0.0.1"] {
        let answer = pretend.send("/machine/sync", &body, &[("Origin", origin)]);
        assert_eq!(answer.status, 403);
        let answer = raw(
            pretend.port,
            "POST",
            "/machine/challenge",
            &[("Origin", origin)],
            "",
        );
        assert_eq!(answer.status, 403);
    }
    assert_eq!(pretend.send("/machine/sync", &body, &[]).status, 200);

    // The token of the app counts for nothing here, and nothing of this is on the app's port.
    let auth = format!("Bearer {TOKEN}");
    let headers = [("Host", "127.0.0.1"), ("Authorization", auth.as_str())];
    for path in ["/", "/sessions", "/shared", "/variables", "/phones/code"] {
        assert_eq!(raw(server.port, "GET", path, &headers, "").status, 401);
    }
    let answer = server.server().try_post("/machine/challenge", &json!({}));
    assert_eq!(answer.status, 404);
    // The app's port needs its token for all of this.
    let port = server.server().port;
    for path in ["items", "invite", "join", "remove", "leave"] {
        let path = format!("/shared/{path}");
        let answer = raw(port, "POST", &path, &[("Host", "127.0.0.1")], "{}");
        assert_eq!(answer.status, 401, "{path}");
    }
}

#[tokio::test]
async fn the_app_should_hear_of_changes_and_wrong_ones_should_be_refused() {
    let [first, second, _third] = Machine::three().await;
    let mut socket = second.server().connect().await;
    first.set("setting/theme", json!("dark"));
    while socket.next().await.unwrap()["type"] != "shared" {}
    second.until_it_has("setting/theme", json!("dark")).await;
    let me = first.id();
    let address = |address: &str| json!({ "name": "This Mac", "addresses": [address] });
    for (item, content) in [
        ("theme", json!(1)),
        ("setting/", json!(1)),
        ("setting/with space", json!(1)),
        ("setting/large", json!("x".repeat(64 * 1024))),
        (&format!("machine/{me}"), json!({ "removed": true })),
        (
            &format!("machine/{me}"),
            json!({ "name": "", "addresses": [] }),
        ),
        (&format!("machine/{me}"), address("ftp://x:1")),
        (&format!("machine/{me}"), address("http://user@x:1")),
        (
            &format!("machine/{}", "0".repeat(64)),
            address("http://x:1"),
        ),
    ] {
        assert_eq!(first.try_set(item, content).status, 400, "{item}");
    }
    // One can rename another.
    let address = format!("http://127.0.0.1:{}", second.port);
    let about = json!({ "name": "homelab", "addresses": [address] });
    first.set(&format!("machine/{}", second.id()), about);
    let renamed = |now: &Value| machine_of(now, now["me"].as_str().unwrap())["name"] == "homelab";
    second.until("new name", renamed).await;
}
