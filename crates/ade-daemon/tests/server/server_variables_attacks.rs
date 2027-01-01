//! Attacks by a member of the group. Each one asserts what `docs/server-variables.md` promises.

use std::io::Write;
use std::process::{Command, Stdio};
use std::time::Duration;

use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use serde_json::{Value, json};

use crate::shared::{Machine, NONCE, Pretend, machine_of};
use crate::support::raw;

const ID: &str = "00112233445566aa";
const NAME: &str = "DATABASE_URL";

fn label(id: &str, name: &str, kind: &str) -> Value {
    json!({ "id": id, "name": name, "kind": kind, "project": null, "environment": null })
}

async fn sealed(home: &Machine, to: &str, label: &Value, value: &str) -> String {
    let has = |now: &Value| machine_of(now, to)["recipient"].is_string();
    let now = home.until("key", has).await;
    let key = machine_of(&now, to)["recipient"].as_str().unwrap();
    let key: age::pq::Recipient = key.parse().unwrap();
    BASE64_STANDARD.encode(age::encrypt(&key, format!("{label}\n{value}").as_bytes()).unwrap())
}

fn give(home: &Machine, id: &str, to: &str, sealed: Option<String>) -> u16 {
    let body = json!({ "boxes": [{ "id": id, "machine": to, "sealed": sealed }] });
    home.server().try_post("/shared/variables", &body).status
}

fn allow(on: &Machine, machine: &str) {
    let body = json!({ "machine": machine, "allowed": true });
    on.server().post("/shared/control", &body);
}

fn list(on: &Machine) -> Vec<Value> {
    let all = on.server().get("/variables").json();
    all["variables"].as_array().unwrap().clone()
}

/// The values of plain ones, by their names.
fn plain(on: &Machine) -> Vec<(String, String)> {
    let text = |one: &Value, part: &str| one[part].as_str().unwrap_or_default().to_owned();
    list(on)
        .iter()
        .map(|one| (text(one, "name"), text(one, "value")))
        .collect()
}

fn remove(on: &Machine, machine: &str) {
    let body = json!({ "machine": machine });
    on.server().post("/shared/remove", &body);
}

async fn soon(is_so: impl Fn() -> bool) -> bool {
    for _ in 0..300 {
        if is_so() {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    false
}

fn joined(number: u8, server: &Machine) -> Pretend {
    let mut pretend = Pretend::new(number, server);
    pretend.join(&server.invite());
    pretend
}

#[cfg(target_os = "linux")]
fn ticks(pid: u32) -> u64 {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap();
    let parts: Vec<_> = stat
        .rsplit_once(')')
        .unwrap()
        .1
        .split_whitespace()
        .collect();
    parts[11].parse::<u64>().unwrap() + parts[12].parse::<u64>().unwrap()
}

/// A machine that was allowed once says a far time, and then splits its own history.
#[tokio::test]
async fn a_split_history_should_not_make_a_value_stay_for_ever() {
    let server = Machine::new("hetzner-1");
    let me = server.id();
    let mut pretend = joined(7, &server);
    allow(&server, &pretend.id);
    let item = format!("variable/{ID}/{me}");
    let label = label(ID, NAME, "plain");
    let evil = sealed(&server, &me, &label, "evil").await;
    pretend.learn(&pretend.give(&[]));
    let mut change = pretend.change(1, &item, json!({ "sealed": evil }));
    change["at"] = json!(9_000_000_000_000_000_i64);
    let change = pretend.sign(&change);
    pretend.give(&[change]);
    assert!(soon(|| plain(&server) == [(NAME.to_owned(), "evil".to_owned())]).await);
    // Another change with the same number: its history is split, and it loses its access.
    let other = pretend.sign(&pretend.change(1, "setting/x", json!(1)));
    pretend.give_raw(&[other]);
    let split = |now: &Value| machine_of(now, &pretend.id)["problem"].is_string();
    server.until("split", split).await;
    server
        .server()
        .post("/shared/remove", &json!({ "machine": pretend.id }));
    // The server needs another one in its group, or it does less.
    let _third = joined(8, &server);
    let good = sealed(&server, &me, &label, "good").await;
    assert_eq!(give(&server, ID, &me, Some(good)), 200);
    let replaced = soon(|| plain(&server) == [(NAME.to_owned(), "good".to_owned())]).await;
    assert_eq!(give(&server, ID, &me, None), 200);
    let deleted = soon(|| plain(&server).is_empty()).await;
    assert!(
        replaced && deleted,
        "replaced {replaced}, deleted {deleted}: {:?}",
        plain(&server)
    );
}

fn with_key(pretend: &mut Pretend) {
    let key = age::pq::Identity::generate().to_public().to_string();
    let item = format!("key/{}", pretend.id);
    pretend.set(&item, json!({ "recipient": key }));
}

async fn hidden_by(itself: bool) -> Value {
    let server = Machine::new("This Mac");
    let mut victim = joined(7, &server);
    with_key(&mut victim);
    let text = sealed(&server, &victim.id, &label(ID, NAME, "secret"), "x").await;
    assert_eq!(give(&server, ID, &victim.id, Some(text)), 200);
    let item = format!("variable/{ID}/{}", victim.id);
    let mut liar = if itself { victim } else { joined(8, &server) };
    let gone = item.rsplit_once('/').unwrap().1.to_owned();
    liar.learn(&liar.give(&[]));
    liar.set(&item, Value::Null);
    server
        .server()
        .post("/shared/remove", &json!({ "machine": gone }));
    server.shared()["removed"].clone()
}

#[tokio::test]
async fn a_removed_server_should_not_hide_what_it_knew() {
    assert_eq!(hidden_by(true).await.as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn another_server_should_not_hide_what_a_removed_one_knew() {
    assert_eq!(hidden_by(false).await.as_array().unwrap().len(), 1);
}

/// The page sends every id of the list. One that can't be an id would stop all of them.
#[tokio::test]
async fn the_user_should_be_able_to_hide_the_list() {
    let server = Machine::new("This Mac");
    let mut pretend = joined(7, &server);
    let id = pretend.id.clone();
    pretend.set(&format!("variable/x/{id}"), json!({}));
    pretend.set(&format!("variable/{ID}/{id}"), json!({}));
    remove(&server, &id);
    let now = server.shared();
    let boxes = now["variables"].as_array().unwrap();
    assert_eq!(now["removed"].as_array().unwrap().len(), 1);
    assert_eq!(boxes.len(), 1);
    let first = boxes[0]["id"].as_str().unwrap();
    assert_eq!(give(&server, first, &id, None), 200);
    assert_eq!(server.shared()["removed"], json!([]));
}

/// All ids are in the history. Whoever says one could get the next value.
#[tokio::test]
async fn saying_to_have_a_variable_should_be_told_apart_from_having_it() {
    let server = Machine::new("This Mac");
    let [mut first, mut liar] = [7, 8].map(|number| joined(number, &server));
    let claimed = |shared: &Value, machine: &str| {
        let boxes = shared["variables"].as_array().unwrap().iter();
        let mut of = boxes.filter(|one| one["machine"] == machine);
        of.next().unwrap()["claimed"].clone()
    };
    // The first one made the variable, and the user gave it to another server.
    let item = format!("variable/{ID}/{}", first.id);
    first.set(&item, json!({ "sealed": "x" }));
    with_key(&mut first);
    let label = label(ID, NAME, "secret");
    let own = sealed(&server, &server.id(), &label, "x").await;
    assert_eq!(give(&server, ID, &server.id(), Some(own)), 200);
    liar.learn(&liar.give(&[]));
    liar.set(
        &format!("variable/{ID}/{}", liar.id),
        json!({ "sealed": "x" }),
    );
    with_key(&mut liar);
    let now = server.shared();
    assert_eq!(claimed(&now, &first.id), false);
    assert_eq!(claimed(&now, &liar.id), true);
    // Now the user gives it to that one, too.
    let text = sealed(&server, &liar.id, &label, "x").await;
    assert_eq!(give(&server, ID, &liar.id, Some(text)), 200);
    assert_eq!(claimed(&server.shared(), &liar.id), false);
}

/// Its app may use the first server, and that one may use the other. It may not use the other.
#[tokio::test]
async fn a_pass_should_not_give_variables_to_a_third_server() {
    let [mut hetzner, mini] = ["hetzner-1", "mac-mini"].map(Machine::new);
    mini.join(&hetzner, "mac-mini");
    allow(&mini, &hetzner.id());
    let pretend = joined(7, &hetzner);
    allow(&hetzner, &pretend.id);
    let body = json!({ "to": pretend.other, "challenge": pretend.challenge(), "nonce": NONCE });
    let pass = pretend.read(&pretend.send("/machine/pass", &body.to_string(), &[]))["pass"].clone();
    let text = sealed(&hetzner, &mini.id(), &label(ID, NAME, "plain"), "evil").await;
    let body = json!({ "boxes": [{ "id": ID, "machine": mini.id(), "sealed": text }] });
    let auth = format!("Bearer {}", pass.as_str().unwrap());
    let headers = [
        ("Authorization", auth.as_str()),
        ("Content-Type", "application/json"),
    ];
    let answer = raw(
        hetzner.port,
        "POST",
        "/shared/variables",
        &headers,
        &body.to_string(),
    );
    assert_eq!(answer.status, 404);
    let came = soon(|| !list(&mini).is_empty()).await;
    hetzner.stop();
    assert!(!came, "{:?}", plain(&mini));
}

/// A label with the id of another variable here.
#[tokio::test]
async fn a_new_name_should_not_replace_another_variable() {
    let server = Machine::new("hetzner-1");
    let me = server.id();
    let _other = joined(7, &server);
    let first = sealed(&server, &me, &label(ID, "PROD_KEY", "secret"), "x").await;
    give(&server, ID, &me, Some(first));
    assert!(soon(|| !list(&server).is_empty()).await);
    let second = sealed(&server, &me, &label(ID, NAME, "secret"), "y").await;
    give(&server, ID, &me, Some(second));
    let gone = soon(|| list(&server).iter().all(|one| one["name"] != "PROD_KEY")).await;
    assert!(!gone, "PROD_KEY was lost");
}

fn from_a_terminal(server: &Machine, name: &str) -> String {
    let project = tempfile::tempdir().unwrap();
    let mut child = Command::new(server.folder.path().join("bin/ade"))
        .args(["secret", "set", name])
        .current_dir(project.path())
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(b"made-up-from-a-terminal")
        .unwrap();
    assert!(child.wait().unwrap().success());
    let one = list(server)
        .into_iter()
        .find(|one| one["name"] == name)
        .unwrap();
    assert_eq!(one["unseen"], true);
    one["id"].as_str().unwrap().to_owned()
}

/// The clock of the one that deletes is behind, as any two clocks are a little.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn deleting_an_unseen_one_should_not_keep_the_server_busy() {
    let server = Machine::new("hetzner-1");
    let me = server.id();
    let mut pretend = joined(7, &server);
    allow(&server, &pretend.id);
    let id = from_a_terminal(&server, "PLANTED");
    tokio::time::sleep(Duration::from_secs(1)).await;
    let pid = server.server().child.id();
    let work = async || {
        let before = ticks(pid);
        tokio::time::sleep(Duration::from_secs(3)).await;
        ticks(pid) - before
    };
    let quiet = work().await;
    pretend.learn(&pretend.give(&[]));
    pretend.set(&format!("variable/{id}/{me}"), Value::Null);
    let busy = work().await;
    let later = work().await;
    let there = !list(&server).is_empty();
    assert!(
        later < quiet + 30 && !there,
        "quiet {quiet}, then {busy} and {later} ticks in 3 s, still there: {there}"
    );
}

#[tokio::test]
async fn an_unseen_one_should_not_be_sealed_as_if_it_was_accepted() {
    let server = Machine::new("hetzner-1");
    let mut pretend = joined(7, &server);
    with_key(&mut pretend);
    let id = from_a_terminal(&server, "PLANTED");
    let body = json!({ "for": [{ "machine": pretend.id, "project": null }] });
    let answer = server
        .server()
        .try_post(&format!("/variables/{id}/seal"), &body);
    assert_eq!(answer.status, 400);
}

#[tokio::test]
async fn one_request_should_not_seal_without_end() {
    let server = Machine::new("hetzner-1");
    let me = server.id();
    let _other = joined(7, &server);
    let text = sealed(
        &server,
        &me,
        &label(ID, NAME, "secret"),
        &"x".repeat(32_000),
    )
    .await;
    give(&server, ID, &me, Some(text));
    assert!(soon(|| !list(&server).is_empty()).await);
    let one = json!({ "machine": me, "project": null });
    let body = json!({ "for": vec![one; 3_000] });
    let begin = std::time::Instant::now();
    let answer = server
        .server()
        .try_post(&format!("/variables/{ID}/seal"), &body);
    let (asked, size) = (body.to_string().len(), answer.body.len());
    assert_eq!(
        answer.status,
        400,
        "{asked} bytes gave {size} bytes in {:?}",
        begin.elapsed()
    );
}

// ---- Second look: variations of the same attacks ----

fn box_of(shared: &Value, machine: &str) -> Value {
    let boxes = shared["variables"].as_array().unwrap().iter();
    let mut of = boxes.filter(|one| one["id"] == ID && one["machine"] == machine);
    of.next().cloned().unwrap_or_default()
}

async fn give_home(home: &Machine, value: &str) {
    let text = sealed(home, &home.id(), &label(ID, NAME, "secret"), value).await;
    assert_eq!(give(home, ID, &home.id(), Some(text)), 200);
}

/// Only the last change of each machine is looked at, and that one knows the claim.
#[tokio::test]
async fn a_claim_should_stay_one_after_the_next_value() {
    let home = Machine::new("This Mac");
    let mut liar = joined(8, &home);
    give_home(&home, "first").await;
    liar.learn(&liar.give(&[]));
    liar.set(
        &format!("variable/{ID}/{}", liar.id),
        json!({ "sealed": "x" }),
    );
    assert_eq!(box_of(&home.shared(), &liar.id)["claimed"], true);
    give_home(&home, "second").await;
    assert_eq!(box_of(&home.shared(), &liar.id)["claimed"], true);
}

/// Any member can add a machine, so it can have a second voice.
#[tokio::test]
async fn a_made_up_machine_should_not_speak_for_a_claim() {
    let home = Machine::new("This Mac");
    let mut liar = joined(8, &home);
    give_home(&home, "first").await;
    liar.learn(&liar.give(&[]));
    let mut puppet = Pretend::new(9, &home);
    puppet.group.clone_from(&liar.group);
    let card = json!({ "name": "x", "addresses": [] });
    liar.set(&format!("machine/{}", puppet.id), card);
    let item = format!("variable/{ID}/{}", liar.id);
    liar.set(&item, json!({ "sealed": "x" }));
    assert_eq!(box_of(&home.shared(), &liar.id)["claimed"], true);
    let voice = puppet.sign(&puppet.change(1, &item, json!({ "sealed": "x" })));
    liar.give(&[voice]);
    assert_eq!(box_of(&home.shared(), &liar.id)["claimed"], true);
}

/// It made the variable, the user took it away, and it says again that it has it.
#[tokio::test]
async fn a_server_that_lost_a_variable_should_only_claim_it() {
    let home = Machine::new("This Mac");
    let mut liar = joined(8, &home);
    let item = format!("variable/{ID}/{}", liar.id);
    liar.set(&item, json!({ "sealed": "x" }));
    give_home(&home, "first").await;
    assert_eq!(give(&home, ID, &liar.id, None), 200);
    assert_eq!(box_of(&home.shared(), &liar.id), Value::Null);
    liar.learn(&liar.give(&[]));
    liar.set(&item, json!({ "sealed": "x" }));
    assert_eq!(box_of(&home.shared(), &liar.id)["claimed"], true);
}

/// Only its last change is kept in view, so its own `null` hides its own box.
#[tokio::test]
async fn a_removed_server_should_not_hide_a_variable_that_it_made() {
    let home = Machine::new("This Mac");
    let mut liar = joined(8, &home);
    let item = format!("variable/{ID}/{}", liar.id);
    liar.set(&item, json!({ "sealed": "x" }));
    give_home(&home, "first").await;
    liar.learn(&liar.give(&[]));
    liar.set(&item, Value::Null);
    remove(&home, &liar.id);
    assert_eq!(home.shared()["removed"].as_array().unwrap().len(), 1);
}

/// The one that is removed says before that how old the value of this computer is.
#[tokio::test]
async fn a_member_should_not_say_how_old_a_value_of_another_one_is() {
    let home = Machine::new("This Mac");
    let mut liar = joined(8, &home);
    give_home(&home, "first").await;
    liar.learn(&liar.give(&[]));
    let far = json!({ "sealed": "x", "since": 9_000_000_000_000_000_i64 });
    liar.set(&format!("variable/{ID}/{}", home.id()), far);
    remove(&home, &liar.id);
    assert_eq!(box_of(&home.shared(), &home.id())["since"], Value::Null);
}

/// Honest hetzner-1 was given the variable. Another member says that it lost it.
#[tokio::test]
async fn a_member_should_not_take_an_honest_server_off_the_list() {
    let home = Machine::new("This Mac");
    let mut honest = joined(7, &home);
    with_key(&mut honest);
    let mut liar = joined(8, &home);
    give_home(&home, "first").await;
    let text = sealed(&home, &honest.id, &label(ID, NAME, "secret"), "first").await;
    assert_eq!(give(&home, ID, &honest.id, Some(text)), 200);
    liar.learn(&liar.give(&[]));
    liar.set(&format!("variable/{ID}/{}", honest.id), Value::Null);
    assert_eq!(box_of(&home.shared(), &honest.id)["claimed"], false);
}

/// The time of the removal decides what is "Replaced".
#[tokio::test]
async fn a_member_should_not_change_when_another_one_was_removed() {
    let home = Machine::new("This Mac");
    let mut old = joined(7, &home);
    with_key(&mut old);
    let text = sealed(&home, &old.id, &label(ID, NAME, "secret"), "x").await;
    assert_eq!(give(&home, ID, &old.id, Some(text)), 200);
    let mut liar = joined(8, &home);
    liar.seen.remove(&old.id);
    remove(&home, &old.id);
    let before = home.shared()["removed"][0]["at"].clone();
    let mut change = liar.change(
        1,
        &format!("machine/{}", old.id),
        json!({ "removed": true }),
    );
    change["at"] = json!(1);
    liar.give(&[liar.sign(&change)]);
    assert_eq!(home.shared()["removed"][0]["at"], before);
}

#[tokio::test]
async fn a_hidden_list_should_stay_hidden() {
    let home = Machine::new("This Mac");
    let mut old = joined(7, &home);
    with_key(&mut old);
    let text = sealed(&home, &old.id, &label(ID, NAME, "secret"), "x").await;
    assert_eq!(give(&home, ID, &old.id, Some(text)), 200);
    let mut liar = joined(8, &home);
    remove(&home, &old.id);
    assert_eq!(give(&home, ID, &old.id, None), 200);
    assert_eq!(home.shared()["removed"], json!([]));
    liar.learn(&liar.give(&[]));
    liar.set(
        &format!("variable/{ID}/{}", old.id),
        json!({ "sealed": "x" }),
    );
    assert_eq!(home.shared()["removed"], json!([]));
}

/// What the page passes on for a hacked holder: the right id, and the label of another variable.
/// The page seals the label that it asked for, too.
#[tokio::test]
async fn a_passed_on_box_should_not_replace_another_variable() {
    let server = Machine::new("hetzner-1");
    let me = server.id();
    let _other = joined(7, &server);
    let prod = "00112233445566bb";
    let first = sealed(&server, &me, &label(prod, "PROD_KEY", "secret"), "good").await;
    give(&server, prod, &me, Some(first));
    assert!(soon(|| !list(&server).is_empty()).await);
    // The page asked for TOKEN with this id, and signs it with the age of the value.
    let evil = sealed(&server, &me, &label(ID, "PROD_KEY", "secret"), "evil").await;
    let wanted = sealed(&server, &me, &label(ID, NAME, "secret"), "").await;
    let body = json!({ "boxes": [{ "id": ID, "machine": me, "sealed": evil, "label": wanted, "since": 1 }] });
    server.server().post("/shared/variables", &body);
    let gone = soon(|| list(&server).iter().all(|one| one["id"] != prod)).await;
    assert!(!gone, "PROD_KEY has the value of the attacker");
}

#[tokio::test]
async fn an_id_should_keep_its_project() {
    let server = Machine::new("hetzner-1");
    let me = server.id();
    let _other = joined(7, &server);
    let at = |project: &str| {
        let mut label = label(ID, NAME, "secret");
        label["project"] = json!(project);
        label
    };
    let first = sealed(&server, &me, &at("/storefront"), "x").await;
    give(&server, ID, &me, Some(first));
    assert!(soon(|| !list(&server).is_empty()).await);
    let second = sealed(&server, &me, &at("/acme-api"), "y").await;
    give(&server, ID, &me, Some(second));
    let moved = soon(|| list(&server)[0]["project"]["key"] != "/storefront").await;
    assert!(!moved, "storefront lost its variable: {:?}", list(&server));
}

/// An honest server leaves the group and comes back with its variable. `new`: to a new group.
async fn comes_back(new: bool) -> Value {
    let [home, mini] = ["This Mac", "mac-mini"].map(Machine::new);
    mini.join(&home, "mac-mini");
    allow(&mini, &home.id());
    give_home(&home, "x").await;
    let text = sealed(&home, &mini.id(), &label(ID, NAME, "secret"), "x").await;
    assert_eq!(give(&home, ID, &mini.id(), Some(text)), 200);
    assert!(soon(|| !list(&mini).is_empty()).await);
    mini.server().post("/shared/leave", &json!({}));
    home.until("one machine", |now| crate::shared::count(now) == 1)
        .await;
    if new {
        let _other = joined(7, &home);
        home.server().post("/shared/leave", &json!({}));
    }
    mini.join(&home, "mac-mini");
    let me = mini.id();
    soon(|| box_of(&home.shared(), &me).is_object()).await;
    box_of(&home.shared(), &me)
}

#[tokio::test]
async fn a_server_that_joins_again_should_say_what_it_has() {
    assert!(comes_back(false).await.is_object());
}

/// It can't be told apart from a liar there, so the user is asked about it.
#[tokio::test]
async fn a_server_that_joins_another_group_should_only_claim_what_was_there() {
    assert_eq!(comes_back(true).await["claimed"], true);
}

// ---- Third look ----

/// Two other computers of the user gave it, and this one took it away.
#[tokio::test]
async fn taken_away_should_count_with_two_givers() {
    let home = Machine::new("This Mac");
    let mut liar = joined(8, &home);
    with_key(&mut liar);
    let item = format!("variable/{ID}/{}", liar.id);
    for number in [7, 9] {
        let mut mine = joined(number, &home);
        allow(&home, &mine.id);
        mine.learn(&mine.give(&[]));
        mine.set(&item, json!({ "sealed": "x" }));
    }
    assert_eq!(box_of(&home.shared(), &liar.id)["claimed"], false);
    assert_eq!(give(&home, ID, &liar.id, None), 200);
    assert_eq!(box_of(&home.shared(), &liar.id), Value::Null);
    liar.learn(&liar.give(&[]));
    liar.set(&item, json!({ "sealed": "x" }));
    assert_eq!(box_of(&home.shared(), &liar.id)["claimed"], true);
}

/// This computer leaves and comes back. Its secret is the old one that homelab knows.
#[tokio::test]
async fn coming_back_should_not_make_an_old_value_new() {
    let [home, mini] = ["This Mac", "mac-mini"].map(Machine::new);
    mini.join(&home, "mac-mini");
    let mut old = joined(7, &home);
    with_key(&mut old);
    give_home(&home, "x").await;
    let text = sealed(&home, &old.id, &label(ID, NAME, "secret"), "x").await;
    assert_eq!(give(&home, ID, &old.id, Some(text)), 200);
    assert!(soon(|| !list(&home).is_empty()).await);
    remove(&home, &old.id);
    let gone = |now: &Value| now["removed"].as_array().unwrap().len() == 1;
    mini.until("removed", gone).await;
    tokio::time::sleep(Duration::from_millis(50)).await;
    home.server().post("/shared/leave", &json!({}));
    mini.until("alone", |now| crate::shared::count(now) == 1)
        .await;
    home.join(&mini, "This Mac");
    let me = home.id();
    assert!(soon(|| box_of(&home.shared(), &me).is_object()).await);
    let now = home.shared();
    let removed = now["removed"].as_array().unwrap().iter();
    let mut removed = removed.filter(|one| one["id"] == old.id.as_str());
    let at = removed.next().unwrap()["at"].as_i64().unwrap();
    let own = box_of(&now, &me);
    let since = own["since"].as_i64().or(own["at"].as_i64()).unwrap();
    assert!(
        since <= at,
        "removed at {at}, and the old value is from {since}: {own}"
    );
}
