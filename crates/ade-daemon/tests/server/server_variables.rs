//! Variables that the user gives to some servers of the group. `docs/server-variables.md` is the
//! contract.

use std::sync::atomic::{AtomicU8, Ordering};
use std::time::{Duration, Instant};

use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use serde_json::{Value, json};

use crate::shared::{Machine, Pretend, count, machine_of};
use crate::support::{PATIENCE, PATIENCE_FOR_CLIENTS, folder_contains};

const ID: &str = "00112233445566aa";
const NAME: &str = "DATABASE_URL";
const VALUE: &str = "made-up-value-4711";

fn label(id: &str, name: &str, kind: &str) -> Value {
    json!({ "id": id, "name": name, "kind": kind, "project": null, "environment": "development" })
}

fn seal(recipient: &str, label: &Value, value: &str) -> String {
    let key: age::pq::Recipient = recipient.parse().unwrap();
    let text = format!("{label}\n{value}");
    BASE64_STANDARD.encode(age::encrypt(&key, text.as_bytes()).unwrap())
}

/// What the page does: seals for this machine with the key that `home` knows.
async fn boxed(home: &Machine, to: &str, label: &Value, value: &str) -> Value {
    let has_key = |now: &Value| machine_of(now, to)["recipient"].is_string();
    let now = home.until("key of that server", has_key).await;
    let key = machine_of(&now, to)["recipient"].as_str().unwrap();
    json!({ "id": label["id"], "machine": to, "sealed": seal(key, label, value) })
}

fn give(home: &Machine, boxes: &[Value]) {
    let body = json!({ "boxes": boxes });
    let answer = home.server().try_post("/shared/variables", &body);
    assert_eq!(answer.status, 200, "{}", answer.body);
}

fn allow(on: &Machine, machine: &str, allowed: bool) {
    let body = json!({ "machine": machine, "allowed": allowed });
    on.server().post("/shared/control", &body);
}

fn list(machine: &Machine) -> Vec<Value> {
    let answer = machine.server().get("/variables").json();
    assert_eq!(answer["broken"], json!([]));
    answer["variables"].as_array().unwrap().clone()
}

fn names(machine: &Machine) -> Vec<String> {
    let name = |one: &Value| one["name"].as_str().unwrap().to_owned();
    list(machine).iter().map(name).collect()
}

async fn until_names(machine: &Machine, wanted: &[&str]) {
    until(&format!("{wanted:?}"), || names(machine) == wanted).await;
}

async fn until(what: &str, is_so: impl Fn() -> bool) {
    let end = Instant::now() + PATIENCE_FOR_CLIENTS;
    while !is_so() {
        assert!(Instant::now() < end, "it never was: {what}");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

/// The value as this server can use it. Only plain ones are shown, so this seals it for a key of the
/// test, which a member of the group says.
fn value_on(machine: &Machine, id: &str) -> String {
    let key = age::pq::Identity::generate();
    // A key that was removed never comes back.
    static READERS: AtomicU8 = AtomicU8::new(100);
    let mut reader = Pretend::new(READERS.fetch_add(1, Ordering::Relaxed), machine);
    reader.join(&machine.invite());
    let recipient = json!({ "recipient": key.to_public().to_string() });
    let item = format!("key/{}", reader.id);
    reader.set(&item, recipient);
    let body = json!({ "for": [{ "machine": reader.id, "project": null }] });
    let path = format!("/variables/{id}/seal");
    let answer = machine.server().try_post(&path, &body);
    assert_eq!(answer.status, 200, "{}", answer.body);
    let sealed = answer.json()["boxes"][0]["sealed"].clone();
    let sealed = BASE64_STANDARD.decode(sealed.as_str().unwrap()).unwrap();
    let text = String::from_utf8(age::decrypt(&key, &sealed).unwrap()).unwrap();
    machine
        .server()
        .post("/shared/remove", &json!({ "machine": reader.id }));
    text.split_once('\n').unwrap().1.to_owned()
}

/// Three, and the app of the first one may use the others.
async fn three() -> [Machine; 3] {
    let all = Machine::three().await;
    for machine in &all[1..] {
        allow(machine, &all[0].id(), true);
    }
    all
}

#[tokio::test]
async fn a_server_that_was_not_chosen_should_know_neither_name_nor_value() {
    let [mut mac, hetzner, mut mini] = three().await;
    let label = label(ID, NAME, "secret");
    let other = "another-made-up-value-0815";
    let boxes = [
        boxed(&mac, &hetzner.id(), &label, VALUE).await,
        boxed(&mac, &mac.id(), &label, other).await,
    ];
    give(&mac, &boxes);
    until_names(&hetzner, &[NAME]).await;
    until_names(&mac, &[NAME]).await;
    // Each one has its own value, under the same id.
    assert_eq!(list(&hetzner)[0]["id"], ID);
    assert_eq!(value_on(&hetzner, ID), VALUE);
    assert_eq!(value_on(&mac, ID), other);
    // The third one has both boxes.
    let has_both = |now: &Value| now["variables"].as_array().unwrap().len() == 2;
    let now = mini.until("two boxes", has_both).await;
    assert!(now["items"].as_array().unwrap().is_empty(), "{now}");
    assert!(names(&mini).is_empty());
    mini.until_the_others_know().await;
    let answers = ["/shared", "/variables", "/sessions"].map(|path| mini.server().get(path).body);
    mini.stop();
    mac.stop();
    for text in [NAME, VALUE, other] {
        assert!(!folder_contains(mini.folder.path(), text), "{text}");
        assert!(!answers.iter().any(|answer| answer.contains(text)));
    }
    // The value is nowhere in the clear, also where it can be opened.
    assert!(!folder_contains(mac.folder.path(), other));
    assert!(!folder_contains(mac.folder.path(), VALUE));
}

#[tokio::test]
async fn a_server_that_was_off_should_get_what_was_chosen_for_it() {
    let [mac, mut hetzner, mini] = three().await;
    let label = label(ID, NAME, "secret");
    let id = hetzner.id();
    let first = boxed(&mac, &id, &label, VALUE).await;
    let second = boxed(&mac, &mini.id(), &label, VALUE).await;
    hetzner.stop();
    give(&mac, &[first, second]);
    until_names(&mini, &[NAME]).await;
    hetzner.start();
    until_names(&hetzner, &[NAME]).await;
    // A new value for one of them, and then it is taken away again.
    let newer = boxed(&mac, &id, &label, "newer").await;
    give(&mac, &[newer]);
    let end = Instant::now() + PATIENCE;
    while value_on(&hetzner, ID) != "newer" {
        assert!(Instant::now() < end);
    }
    assert_eq!(value_on(&mini, ID), VALUE);
    give(&mac, &[json!({ "id": ID, "machine": id, "sealed": null })]);
    until_names(&hetzner, &[]).await;
    hetzner.stop();
    hetzner.start();
    assert!(names(&hetzner).is_empty());
    assert_eq!(names(&mini), [NAME]);
}

#[tokio::test]
async fn only_a_machine_whose_app_may_use_a_server_should_give_it_variables() {
    let server = Machine::new("hetzner-1");
    let me = server.id();
    let mut pretend = Pretend::new(7, &server);
    pretend.join(&server.invite());
    let item = format!("variable/{ID}/{me}");
    let content = |one: &Value| json!({ "sealed": one["sealed"] });
    let label = label(ID, NAME, "secret");
    let first = boxed(&server, &me, &label, VALUE).await;
    pretend.set(&item, content(&first));
    // It is kept, but it doesn't count, and the app hears nothing of it.
    assert_eq!(server.shared()["variables"], json!([]));
    // Something later that is taken, so that there was time for the first one.
    let mark = async |id: &str, name: &str| {
        let label = crate::server_variables::label(id, name, "plain");
        give(&server, &[boxed(&server, &me, &label, "x").await]);
        until(name, || names(&server).contains(&name.to_owned())).await;
    };
    mark("ffeeddccbbaa9988", "MARK_ONE").await;
    assert_eq!(names(&server), ["MARK_ONE"]);
    // With the yes of the user, it counts at once.
    allow(&server, &pretend.id, true);
    until_names(&server, &[NAME, "MARK_ONE"]).await;
    let newer = boxed(&server, &me, &label, "newer").await;
    pretend.set(&item, content(&newer));
    let rewritten = || server.shared()["variables"].as_array().unwrap().len() == 2;
    until("both", rewritten).await;
    let end = Instant::now() + PATIENCE;
    while value_on(&server, ID) != "newer" {
        assert!(Instant::now() < end);
    }
    // Without it, nothing changes any more, and nothing older comes back.
    allow(&server, &pretend.id, false);
    pretend.set(&item, Value::Null);
    mark("ffeeddccbbaa9977", "MARK_TWO").await;
    assert_eq!(names(&server), [NAME, "MARK_ONE", "MARK_TWO"]);
    assert_eq!(value_on(&server, ID), "newer");
}

#[tokio::test]
async fn what_does_not_fit_should_be_left_out() {
    let server = Machine::new("hetzner-1");
    let me = server.id();
    let _other = {
        let mut pretend = Pretend::new(7, &server);
        pretend.join(&server.invite());
        // A key that somebody else says for this server is worth nothing.
        let key = age::pq::Identity::generate().to_public().to_string();
        let has_key = |now: &Value| machine_of(now, &me)["recipient"].is_string();
        let own = server.until("own key", has_key).await;
        let own = machine_of(&own, &me)["recipient"].clone();
        pretend.set(&format!("key/{me}"), json!({ "recipient": key }));
        assert_eq!(machine_of(&server.shared(), &me)["recipient"], own);
        assert!(machine_of(&server.shared(), &pretend.id)["recipient"].is_null());
        pretend
    };
    let secret = label(ID, NAME, "secret");
    give(&server, &[boxed(&server, &me, &secret, VALUE).await]);
    until_names(&server, &[NAME]).await;
    let stranger = age::pq::Identity::generate().to_public().to_string();
    let b = "ffeeddccbbaa9988";
    let with = |id: &str, sealed: String| json!({ "id": id, "machine": me, "sealed": sealed });
    let wrong = [
        // For another variable, and one that nobody here can open.
        with(
            b,
            boxed(&server, &me, &secret, "x").await["sealed"]
                .as_str()
                .unwrap()
                .into(),
        ),
        with(b, seal(&stranger, &label(b, "STRANGE", "secret"), "x")),
        boxed(&server, &me, &label(b, "LD_PRELOAD", "secret"), "x").await,
        boxed(&server, &me, &label(b, "EMPTY", "secret"), "").await,
        // In the place of the secret, and as the secret itself.
        boxed(&server, &me, &label(b, NAME, "plain"), "shown").await,
        boxed(&server, &me, &label(ID, NAME, "plain"), "shown").await,
    ];
    for one in wrong {
        give(&server, &[one]);
    }
    let marker = label("0000000000000001", "MARK", "plain");
    give(&server, &[boxed(&server, &me, &marker, "x").await]);
    until_names(&server, &[NAME, "MARK"]).await;
    assert_eq!(value_on(&server, ID), VALUE);
    // A secret takes the place of another one with its name, and the old id is gone for all.
    give(
        &server,
        &[boxed(&server, &me, &label(b, NAME, "secret"), "new").await],
    );
    until("the new id", || list(&server)[0]["id"] == b).await;
    assert_eq!(names(&server), [NAME, "MARK"]);
    let gone = |now: &Value| {
        let mut boxes = now["variables"].as_array().unwrap().iter();
        !boxes.any(|one| one["id"] == ID)
    };
    server.until("old id that is gone", gone).await;
    // The request itself can be wrong, too.
    let fine = boxed(&server, &me, &secret, VALUE).await;
    let with = |part: &str, value: Value| {
        let mut one = fine.clone();
        one[part] = value;
        json!({ "boxes": [fine, one] })
    };
    for body in [
        json!({ "boxes": [] }),
        with("id", json!("../x")),
        with("machine", json!("0".repeat(64))),
        with("sealed", json!("x")),
        with("sealed", json!(BASE64_STANDARD.encode("made-up"))),
    ] {
        let answer = server.server().try_post("/shared/variables", &body);
        assert_eq!(answer.status, 400, "{}", answer.body);
    }
    assert!(!names(&server).is_empty());
}

#[tokio::test]
async fn others_should_get_a_locked_copy_of_what_is_only_here() {
    let [mac, hetzner] = ["This Mac", "hetzner-1"].map(Machine::new);
    let add = |machine: &Machine, name: &str| {
        let one = json!({ "name": name, "kind": "secret", "value": VALUE, "project": null, "environment": null });
        let body = json!({ "variables": [one], "replace": true });
        machine.server().post("/variables", &body);
    };
    // Before it has others, nothing is shared.
    add(&hetzner, NAME);
    assert_eq!(hetzner.shared()["variables"], json!([]));
    hetzner.join(&mac, "hetzner-1");
    let boxes =
        |count: usize| move |now: &Value| now["variables"].as_array().unwrap().len() == count;
    let now = mac.until("the box", boxes(1)).await;
    let id = list(&hetzner)[0]["id"].clone();
    assert_eq!(now["variables"][0]["id"], id);
    assert_eq!(now["variables"][0]["machine"], hetzner.id());
    assert!(names(&mac).is_empty());
    // A new value gives a new box, and the end of the variable ends it.
    let at = now["variables"][0]["at"].clone();
    add(&hetzner, NAME);
    mac.until("a newer box", |now| now["variables"][0]["at"] != at)
        .await;
    add(&hetzner, "SECOND");
    mac.until("two boxes", boxes(2)).await;
    let path = format!("/variables/{}/remove", id.as_str().unwrap());
    hetzner.server().post(&path, &json!({}));
    mac.until("one box", boxes(1)).await;

    // The app of this Mac gives it one, and another one of the group. The one that has it seals it.
    allow(&hetzner, &mac.id(), true);
    let id = list(&hetzner)[0]["id"].as_str().unwrap().to_owned();
    let seal = |to: &str| {
        let body = json!({ "for": [{ "machine": to, "project": "/srv/acme-api" }] });
        hetzner
            .server()
            .try_post(&format!("/variables/{id}/seal"), &body)
    };
    mac.until("its key", |now| {
        machine_of(now, &mac.id())["recipient"].is_string()
    })
    .await;
    hetzner
        .until("its key", |now| {
            machine_of(now, &mac.id())["recipient"].is_string()
        })
        .await;
    let answer = seal(&mac.id());
    assert_eq!(answer.status, 200, "{}", answer.body);
    assert!(!answer.body.contains("SECOND") && !answer.body.contains(VALUE));
    give(&mac, answer.json()["boxes"].as_array().unwrap());
    until_names(&mac, &["SECOND"]).await;
    assert_eq!(list(&mac)[0]["project"]["key"], "/srv/acme-api");
    assert_eq!(value_on(&mac, &id), VALUE);
    assert_eq!(seal(&"0".repeat(64)).status, 400);

    // One that is removed keeps what it has. The others see what was there.
    let gone = hetzner.id();
    mac.server()
        .post("/shared/remove", &json!({ "machine": gone }));
    let now = mac.until("the removal", |now| count(now) == 1).await;
    assert_eq!(now["removed"][0]["id"], gone);
    assert_eq!(now["removed"][0]["name"], "hetzner-1");
    hetzner
        .until("a start alone", |now| now["me"] != gone)
        .await;
    assert_eq!(names(&hetzner), ["SECOND"]);
    assert_eq!(hetzner.shared()["variables"], json!([]));
    // Also the one that it deleted itself is there, because it knew the value.
    let known = now["variables"].as_array().unwrap().iter();
    let known = known.filter(|one| one["machine"] == gone.as_str());
    let end = known.map(|one| json!({ "id": one["id"], "machine": gone, "sealed": null }));
    let end: Vec<_> = end.collect();
    assert_eq!(end.len(), 2);
    // The user ends the list.
    give(&mac, &end);
    assert_eq!(mac.shared()["removed"], json!([]));
    assert_eq!(names(&mac), ["SECOND"]);
}

#[tokio::test]
async fn a_computer_that_only_controls_should_lose_variables_and_get_new_ones_later() {
    let [mac, mut hetzner, _mini] = three().await;
    let other = "ffeeddccbbaa0099";
    let old = label(ID, NAME, "secret");
    let new = label(other, "TOKEN", "secret");
    let to = hetzner.id();
    give(&mac, &[boxed(&mac, &to, &old, VALUE).await]);
    until_names(&hetzner, &[NAME]).await;
    hetzner.start_as_client();
    give(&mac, &[boxed(&mac, &to, &new, VALUE).await]);
    give(&mac, &[json!({ "id": ID, "machine": to, "sealed": null })]);
    // Both come with the same copy, so the new one had its chance.
    until_names(&hetzner, &[]).await;
    let has_new = |now: &Value| {
        let all = now["variables"].as_array().unwrap();
        all.iter().any(|one| one["id"] == other)
    };
    hetzner.until("the box of the new one", has_new).await;
    assert!(names(&hetzner).is_empty());
    hetzner.stop();
    hetzner.port = 0;
    hetzner.start();
    until_names(&hetzner, &["TOKEN"]).await;
}
