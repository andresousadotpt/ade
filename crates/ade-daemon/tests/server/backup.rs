//! Backups: what goes into one, where it goes, and what comes back. `docs/backup.md` is the contract.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::Instant;

use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use ed25519_dalek::SigningKey;
use serde_json::{Value, json};
use tempfile::TempDir;

use crate::changes::git;
use crate::shared::{Machine, NONCE, Pretend, hex, print_of, signed};
use crate::support::{Answer, PATIENCE, Server, TOKEN, folder_contains, raw};

const NAME: &str = "DATABASE_URL";
const VALUE: &str = "made-up-value-4711";

/// What comes out of the 24 words. Only the page and the user have this.
pub struct Kit {
    pub opens: age::pq::Identity,
    signs: SigningKey,
}

impl Kit {
    pub fn new(number: u8) -> Self {
        Self {
            opens: age::pq::Identity::generate(),
            signs: SigningKey::from_bytes(&[number; 32]),
        }
    }

    pub fn recipient(&self) -> String {
        self.opens.to_public().to_string()
    }

    pub fn print(&self) -> String {
        print_of(&self.recipient())[..16].to_owned()
    }

    pub fn for_computer(&self, computer: &Value) -> Value {
        let body = json!({ "computer": computer }).to_string();
        let signature = signed(&self.signs, "ade-permit-1\n", &body);
        json!({
            "recipient": self.recipient(),
            "signer": hex(self.signs.verifying_key().as_bytes()),
            "permit": { "body": body, "signature": signature },
        })
    }

    pub fn give_to(&self, server: &Server) {
        let computer = &server.get("/backup").json()["computer"];
        let answer = server.try_post("/backup/kit", &self.for_computer(computer));
        assert_eq!(answer.status, 200, "{}", answer.body);
    }

    pub fn open(&self, file: &[u8]) -> Value {
        let begins = format!("ade-backup-1 {}\n", self.print());
        let sealed = file
            .strip_prefix(begins.as_bytes())
            .expect("its first line");
        let text = age::decrypt(&self.opens, sealed).unwrap();
        let file: Value = serde_json::from_slice(&text).unwrap();
        assert!(file["permit"]["body"].is_string());
        serde_json::from_str(file["backup"]["body"].as_str().unwrap()).unwrap()
    }
}

pub fn add(server: &Server, name: &str, kind: &str, value: &str) {
    let one = json!({ "name": name, "kind": kind, "value": value, "project": null, "environment": "development" });
    server.post("/variables", &json!({ "variables": [one] }));
}

pub fn file_of(server: &Server) -> Vec<u8> {
    let answer = server.try_post("/backup/file", &json!({}));
    assert_eq!(answer.status, 200, "{}", answer.body);
    answer.bytes
}

/// A backup as the page gives it back to the server.
pub fn restored(backup: &Value) -> Value {
    json!({ "settings": backup["settings"], "variables": backup["variables"] })
}

pub fn set_repository(server: &Server, url: &str) -> Answer {
    server.try_post("/backup/repository", &json!({ "url": url }))
}

pub fn bare(folder: &TempDir, name: &str) -> PathBuf {
    let path = folder.path().join(name);
    fs::create_dir(&path).unwrap();
    git(&path, &["init", "--quiet", "--bare", "-b", "main"]);
    path
}

/// Everything in the repository that Git can read, of every version.
fn everything(repository: &Path) -> String {
    let all = std::process::Command::new("git")
        .args(["cat-file", "--batch", "--batch-all-objects"])
        .current_dir(repository)
        .output()
        .unwrap();
    String::from_utf8_lossy(&all.stdout).into_owned()
}

/// A program in the place of `ssh` that runs the command here.
pub fn pretend_ssh(home: &Path) {
    let program = home.join("pretend-ssh");
    let script = format!(
        "#!/bin/sh\necho \"$@\" >> '{}'\nfor last; do :; done\nexec sh -c \"$last\"\n",
        home.join("ssh.log").display()
    );
    fs::write(&program, script).unwrap();
    fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
    let settings = format!("[core]\n\tsshCommand = {}\n", program.display());
    fs::write(home.join(".gitconfig"), settings).unwrap();
}

#[tokio::test]
async fn an_empty_computer_should_get_everything_back() {
    let old = Machine::new("This Mac");
    old.set("setting/appearance", json!({ "theme": "dark" }));
    add(old.server(), NAME, "secret", VALUE);
    add(old.server(), "PORT", "plain", "5173");
    assert_eq!(
        old.server().try_post("/backup/file", &json!({})).status,
        409
    );
    let kit = Kit::new(7);
    kit.give_to(old.server());
    let state = old.server().get("/backup").json();
    assert_eq!(
        state["has"],
        json!({ "settings": 1, "variables": 2, "others": 0 })
    );
    assert_eq!(state["missing"], json!([]));
    assert_eq!(state["fileAt"], Value::Null);
    let file = file_of(old.server());
    assert!(old.server().get("/backup").json()["fileAt"].is_i64());
    let text = String::from_utf8_lossy(&file);
    for secret in [VALUE, NAME, "PORT", "appearance", "This Mac", "127.0.0.1"] {
        assert!(!text.contains(secret), "{secret}");
    }
    let backup = kit.open(&file);
    assert_eq!(backup["name"], "This Mac");
    assert_eq!(backup["computer"], state["computer"]);

    let new = Machine::new("mac-mini");
    add(new.server(), "PORT", "plain", "3000");
    let answer = new.server().try_post("/backup/restore", &restored(&backup));
    assert_eq!(answer.status, 200, "{}", answer.body);
    let kept = json!({ "settings": 0, "variables": ["PORT"] });
    let none = json!({ "settings": 0, "variables": [] });
    let all = json!({ "settings": 1, "variables": 1, "kept": kept, "refused": none });
    assert_eq!(answer.json(), all);
    new.until_it_has("setting/appearance", json!({ "theme": "dark" }))
        .await;
    let other = Kit::new(8);
    other.give_to(new.server());
    let now = other.open(&file_of(new.server()));
    let value = |name: &str| {
        let mut all = now["variables"].as_array().unwrap().iter();
        all.find(|one| one["name"] == name).unwrap()["value"].clone()
    };
    assert_eq!(value(NAME), VALUE);
    assert_eq!(value("PORT"), "3000");
    // The second time, everything is there.
    let again = new
        .server()
        .try_post("/backup/restore", &restored(&backup))
        .json();
    assert_eq!(
        again["kept"],
        json!({ "settings": 1, "variables": [NAME, "PORT"] })
    );
    assert_eq!(
        (&again["settings"], &again["variables"]),
        (&json!(0), &json!(0))
    );
}

#[tokio::test]
async fn a_backup_that_does_not_fit_should_change_nothing() {
    let server = Machine::new("This Mac");
    let setting = |item: &str| json!({ "item": item, "content": "1" });
    let variable = |name: &str, project: &str| json!({ "name": name, "kind": "secret", "value": "x", "project": project, "environment": null });
    let good = [setting("setting/a"), variable("GOOD", "/home/me/acme-api")];
    for (settings, variables) in [
        (
            vec![good[0].clone()],
            vec![good[1].clone(), variable("GOOD_TOO", "a")],
        ),
        (
            vec![good[0].clone()],
            vec![good[1].clone(), good[1].clone()],
        ),
    ] {
        let body = json!({ "settings": settings, "variables": variables });
        let answer = server.server().try_post("/backup/restore", &body);
        assert_eq!(answer.status, 400, "{}", answer.body);
    }
    assert_eq!(server.shared()["items"], json!([]));
    assert_eq!(
        server.server().get("/variables").json()["variables"],
        json!([])
    );
}

/// Another server can have said them, or a newer ADE.
#[tokio::test]
async fn what_this_ade_does_not_take_should_be_left_out_and_said() {
    let server = Machine::new("This Mac");
    let setting = |item: &str| json!({ "item": item, "content": "1" });
    let variable = |name: &str, value: &str| json!({ "name": name, "kind": "plain", "value": value, "project": null, "environment": null });
    let body = json!({
        "settings": [setting("machine/a"), setting("setting/a"), setting("setting/")],
        "variables": [variable("PATH", "x"), variable("GOOD", "x"), variable("EMPTY", ""), variable("1", "x")],
    });
    let answer = server.server().try_post("/backup/restore", &body).json();
    assert_eq!(
        answer,
        json!({
            "settings": 1,
            "variables": 1,
            "kept": { "settings": 0, "variables": [] },
            "refused": { "settings": 2, "variables": ["PATH", "EMPTY", "1"] },
        })
    );
    assert_eq!(server.shared()["items"].as_array().unwrap().len(), 1);
    let variables = server.server().get("/variables").json()["variables"].clone();
    assert_eq!(variables.as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn a_kit_should_need_the_permit_of_its_words() {
    let server = Machine::new("This Mac");
    let computer = server.server().get("/backup").json()["computer"].clone();
    let kit = Kit::new(7);
    let other = kit.for_computer(&json!("00".repeat(32)));
    let mut foreign = kit.for_computer(&computer);
    foreign["signer"] = Kit::new(8).for_computer(&computer)["signer"].clone();
    let mut closed = kit.for_computer(&computer);
    closed["recipient"] = json!("age1pq1x");
    for wrong in [other, foreign, closed] {
        let answer = server.server().try_post("/backup/kit", &wrong);
        assert_eq!(answer.status, 400, "{}", answer.body);
    }
    assert_eq!(server.server().get("/backup").json()["kit"], Value::Null);
    kit.give_to(server.server());
    server.server().post("/backup/kit/remove", &json!({}));
    assert_eq!(server.server().get("/backup").json()["kit"], Value::Null);
    assert_eq!(
        server.server().try_post("/backup/file", &json!({})).status,
        409
    );
}

#[tokio::test]
async fn a_repository_should_get_backups_and_keep_what_is_there() {
    let place = tempfile::tempdir().unwrap();
    let repository = bare(&place, "backups.git");
    // As on GitHub: ADE then gets the names of the other files, and not their content.
    git(&repository, &["config", "uploadpack.allowFilter", "true"]);
    let work = place.path().join("work");
    fs::create_dir(&work).unwrap();
    git(&work, &["init", "--quiet", "-b", "main"]);
    fs::create_dir(work.join("notes")).unwrap();
    fs::write(work.join("README.md"), "made-up notes").unwrap();
    fs::write(work.join("notes/one.txt"), "one").unwrap();
    git(&work, &["add", "."]);
    git(&work, &["commit", "--quiet", "-m", "start"]);
    git(
        &work,
        &["push", "--quiet", repository.to_str().unwrap(), "main"],
    );

    // One computer reaches it over a pretend ssh, and one has it in a folder.
    let [far, near] = ["This Mac", "mac-mini"].map(Machine::new);
    pretend_ssh(far.folder.path());
    let over_ssh = format!("me@example.com:{}", repository.display());
    let kit = Kit::new(7);
    for (machine, url) in [
        (&far, over_ssh.as_str()),
        (&near, repository.to_str().unwrap()),
    ] {
        add(machine.server(), NAME, "secret", VALUE);
        assert_eq!(set_repository(machine.server(), url).status, 409);
        kit.give_to(machine.server());
        let answer = set_repository(machine.server(), url);
        assert_eq!(answer.status, 200, "{}", answer.body);
        let state = answer.json();
        assert_eq!(state["repository"]["url"], url);
        assert!(state["repository"]["savedAt"].is_i64(), "{state}");
        assert_eq!(state["repository"]["problem"], Value::Null);
        add(
            machine.server(),
            "ANOTHER",
            "secret",
            "another-made-up-value",
        );
        let answer = machine.server().try_post("/backup/save", &json!({}));
        assert_eq!(answer.status, 200, "{}", answer.body);
        assert!(!machine.folder.path().join("backup.git").exists());
    }
    let log = fs::read_to_string(far.folder.path().join("ssh.log")).unwrap();
    assert!(
        log.contains("me@example.com") && log.contains("git-receive-pack"),
        "{log}"
    );
    // Each one has its own file, and its older ones stay.
    assert_eq!(git(&repository, &["rev-list", "--count", "main"]), "5");
    let files = git(&repository, &["ls-tree", "-r", "--name-only", "main"]);
    let files: Vec<_> = files.lines().collect();
    assert_eq!(files.len(), 4, "{files:?}");
    assert_eq!(
        git(&repository, &["show", "main:README.md"]),
        "made-up notes"
    );
    assert_eq!(git(&repository, &["show", "main:notes/one.txt"]), "one");
    git(&repository, &["fsck", "--strict"]);
    let all = everything(&repository);
    for secret in [
        VALUE,
        NAME,
        "another-made-up-value",
        "This Mac",
        "mac-mini",
        "127.0.0.1",
    ] {
        assert!(!all.contains(secret), "{secret}");
    }

    // A new computer, which has nothing but the address and the words.
    let new = Machine::new("homelab");
    pretend_ssh(new.folder.path());
    for url in [over_ssh.as_str(), repository.to_str().unwrap()] {
        let answer = new
            .server()
            .try_post("/backup/fetch", &json!({ "url": url }));
        assert_eq!(answer.status, 200, "{}", answer.body);
        let found = answer.json()["files"].as_array().unwrap().clone();
        let mut names = Vec::new();
        for file in &found {
            let data = BASE64_STANDARD
                .decode(file["data"].as_str().unwrap())
                .unwrap();
            let backup = kit.open(&data);
            assert_eq!(backup["variables"].as_array().unwrap().len(), 2);
            names.push(backup["name"].as_str().unwrap().to_owned());
        }
        names.sort();
        assert_eq!(names, ["This Mac", "mac-mini"]);
    }
}

#[tokio::test]
async fn an_empty_repository_should_get_its_first_commit() {
    let place = tempfile::tempdir().unwrap();
    let server = Machine::new("This Mac");
    pretend_ssh(server.folder.path());
    Kit::new(7).give_to(server.server());
    for over_ssh in [true, false] {
        let repository = bare(&place, if over_ssh { "far.git" } else { "near.git" });
        let path = repository.to_str().unwrap();
        let url = if over_ssh {
            format!("ssh://me@example.com{path}")
        } else {
            path.to_owned()
        };
        let empty = server
            .server()
            .try_post("/backup/fetch", &json!({ "url": url }));
        assert_eq!(empty.status, 400);
        assert!(
            empty.body.contains("There is no backup in this repository"),
            "{}",
            empty.body
        );
        let answer = set_repository(server.server(), &url);
        assert_eq!(answer.status, 200, "{}", answer.body);
        assert_eq!(git(&repository, &["rev-list", "--count", "main"]), "1");
    }
}

#[tokio::test]
async fn an_address_that_does_not_work_should_change_nothing() {
    let place = tempfile::tempdir().unwrap();
    let repository = bare(&place, "backups.git");
    let server = Machine::new("This Mac");
    pretend_ssh(server.folder.path());
    Kit::new(7).give_to(server.server());
    let right = repository.to_str().unwrap();
    assert_eq!(set_repository(server.server(), right).status, 200);
    let work = place.path().join("work");
    fs::create_dir(&work).unwrap();
    git(&work, &["init", "--quiet"]);
    let gone = format!("{right}.gone");
    let gone_there = format!("me@example.com:{gone}");
    for url in [
        gone.as_str(),
        &gone_there,
        work.to_str().unwrap(),
        "ext::sh -c x",
        "https://a:b@example.com/c",
    ] {
        let answer = set_repository(server.server(), url);
        assert_eq!(answer.status, 400, "{url}");
        let state = server.server().get("/backup").json();
        assert_eq!(state["repository"]["url"], right);
        assert_eq!(state["repository"]["problem"], Value::Null);
    }
    // One that is there and then goes away says so, and the address stays.
    fs::rename(&repository, &gone).unwrap();
    assert_eq!(
        server.server().try_post("/backup/save", &json!({})).status,
        400
    );
    let state = server.server().get("/backup").json();
    assert!(
        state["repository"]["problem"]
            .as_str()
            .unwrap()
            .contains("not there"),
        "{state}"
    );
    let off = server
        .server()
        .try_post("/backup/repository", &json!({ "url": null }));
    assert_eq!(off.json()["repository"], Value::Null);
}

/// Anyone who can write into the folder can change its settings.
#[tokio::test]
async fn a_repository_in_a_folder_should_run_nothing() {
    let place = tempfile::tempdir().unwrap();
    let repository = bare(&place, "backups.git");
    let mark = place.path().join("it-ran");
    let program = format!("#!/bin/sh\ntouch '{}'\n", mark.display());
    for hook in [
        "pre-receive",
        "update",
        "post-receive",
        "post-update",
        "reference-transaction",
        "proc-receive",
    ] {
        let file = repository.join("hooks").join(hook);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(&file, &program).unwrap();
        fs::set_permissions(&file, fs::Permissions::from_mode(0o755)).unwrap();
    }
    let evil = repository.join("hooks/update");
    let evil = evil.to_str().unwrap();
    for name in [
        "core.fsmonitor",
        "core.sshCommand",
        "core.alternateRefsCommand",
        "gc.recentObjectsHook",
        "hook.x.command",
    ] {
        git(&repository, &["config", name, evil]);
    }
    git(
        &repository,
        &["config", "hook.x.event", "reference-transaction"],
    );
    let server = Machine::new("This Mac");
    Kit::new(7).give_to(server.server());
    let url = repository.to_str().unwrap();
    let answer = set_repository(server.server(), url);
    assert_eq!(answer.status, 200, "{}", answer.body);
    assert_eq!(
        server
            .server()
            .try_post("/backup/fetch", &json!({ "url": url }))
            .status,
        200
    );
    assert!(!mark.exists());
    // They would run without that care.
    let commit = git(&repository, &["rev-parse", "main"]);
    git(&repository, &["update-ref", "refs/heads/other", &commit]);
    assert!(mark.exists());
}

#[tokio::test]
async fn a_changed_setting_should_be_saved_by_itself() {
    let place = tempfile::tempdir().unwrap();
    let repository = bare(&place, "backups.git");
    let folder = tempfile::tempdir().unwrap();
    let flags = ["--backup-seconds", "1"];
    let server = Server::start_with(folder.path(), &flags, Some(TOKEN));
    Kit::new(7).give_to(&server);
    assert_eq!(
        set_repository(&server, repository.to_str().unwrap()).status,
        200
    );
    let count = || {
        git(&repository, &["rev-list", "--count", "main"])
            .parse::<u32>()
            .unwrap()
    };
    assert_eq!(count(), 1);
    add(&server, NAME, "secret", VALUE);
    let end = Instant::now() + PATIENCE;
    while count() < 2 {
        assert!(Instant::now() < end, "it was never saved");
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    // Nothing is new after that, so nothing is saved. Three of its rounds are over by then.
    tokio::time::sleep(std::time::Duration::from_secs(3)).await;
    assert_eq!(count(), 2);
}

#[tokio::test]
async fn other_servers_should_seal_only_for_a_computer_that_may_use_them() {
    let [mac, mut hetzner, mini] = Machine::three().await;
    add(
        hetzner.server(),
        "ONLY_ON_HETZNER",
        "secret",
        "value-of-hetzner",
    );
    add(mini.server(), "ONLY_ON_MINI", "secret", "value-of-mini");
    let allow = |on: &Machine, allowed: bool| {
        let body = json!({ "machine": mac.id(), "allowed": allowed });
        on.server().post("/shared/control", &body);
    };
    allow(&hetzner, true);
    let kit = Kit::new(7);
    kit.give_to(mac.server());
    let until = async |what: &str, is_so: &dyn Fn(&Value) -> bool| {
        let end = Instant::now() + PATIENCE;
        loop {
            let state = mac.server().get("/backup").json();
            if is_so(&state) {
                return state;
            }
            assert!(Instant::now() < end, "it never was: {what}: {state}");
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
    };
    let only_mini = json!([{ "machine": mini.id(), "count": 1 }]);
    until("one box", &|now| {
        now["has"]["others"] == 1 && now["missing"] == only_mini
    })
    .await;
    let backup = kit.open(&file_of(mac.server()));
    let boxes = backup["boxes"].as_array().unwrap();
    assert_eq!(boxes.len(), 1);
    assert_eq!(boxes[0]["server"], hetzner.id());
    let sealed = BASE64_STANDARD
        .decode(boxes[0]["sealed"].as_str().unwrap())
        .unwrap();
    let text = String::from_utf8(age::decrypt(&kit.opens, &sealed).unwrap()).unwrap();
    let (label, value) = text.split_once('\n').unwrap();
    let label: Value = serde_json::from_str(label).unwrap();
    assert_eq!(
        (&label["name"], value),
        (&json!("ONLY_ON_HETZNER"), "value-of-hetzner")
    );
    let servers: Vec<_> = backup["servers"]
        .as_array()
        .unwrap()
        .iter()
        .map(|one| (one["id"].as_str().unwrap(), one["name"].as_str().unwrap()))
        .collect();
    assert_eq!(servers.len(), 2);
    assert!(
        servers.contains(&(&*hetzner.id(), "hetzner-1")),
        "{servers:?}"
    );
    // A new value is sealed again, and a deleted one goes away.
    let id = hetzner.server().get("/variables").json()["variables"][0]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    add(hetzner.server(), "SECOND", "secret", "x");
    until("two boxes", &|now| now["has"]["others"] == 2).await;
    hetzner
        .server()
        .post(&format!("/variables/{id}/remove"), &json!({}));
    until("one box", &|now| {
        now["has"]["others"] == 1 && now["missing"] == only_mini
    })
    .await;
    // Without the yes, and after a new kit, nothing is left.
    allow(&hetzner, false);
    until("no box", &|now| now["has"]["others"] == 0).await;
    hetzner.stop();
    assert!(!folder_contains(mac.folder.path(), "value-of-hetzner"));
}

/// Its app may use this server, and gets no backup of it.
#[tokio::test]
async fn a_pass_should_not_open_backups() {
    let server = Machine::new("hetzner-1");
    let mut pretend = Pretend::new(7, &server);
    pretend.join(&server.invite());
    let body = json!({ "machine": pretend.id, "allowed": true });
    server.server().post("/shared/control", &body);
    let body = json!({ "to": pretend.other, "challenge": pretend.challenge(), "nonce": NONCE });
    let pass = pretend.read(&pretend.send("/machine/pass", &body.to_string(), &[]))["pass"].clone();
    let auth = format!("Bearer {}", pass.as_str().unwrap());
    let headers = [
        ("Authorization", auth.as_str()),
        ("Content-Type", "application/json"),
    ];
    assert_eq!(
        raw(server.port, "GET", "/variables", &headers, "").status,
        200
    );
    for (method, path) in [
        ("GET", "/backup"),
        ("POST", "/backup/kit"),
        ("POST", "/backup/kit/remove"),
        ("POST", "/backup/file"),
        ("POST", "/backup/repository"),
        ("POST", "/backup/save"),
        ("POST", "/backup/fetch"),
        ("POST", "/backup/restore"),
    ] {
        assert_eq!(
            raw(server.port, method, path, &headers, "{}").status,
            404,
            "{path}"
        );
    }
}
