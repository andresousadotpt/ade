//! Attacks on backups. Each one asserts what `docs/backup.md` promises.

use std::fs;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use ed25519_dalek::SigningKey;
use serde_json::{Value, json};

use crate::backup::{Kit, add, bare, file_of, pretend_ssh, restored, set_repository};
use crate::changes::git;
use crate::shared::{Machine, Pretend, hex};
use crate::support::{PATIENCE, Server, TOKEN, folder_contains};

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

async fn until(on: &Machine, what: &str, is_so: impl Fn(&Value) -> bool) -> Value {
    let end = Instant::now() + PATIENCE;
    loop {
        let state = on.server().get("/backup").json();
        if is_so(&state) {
            return state;
        }
        assert!(Instant::now() < end, "it never was: {what}: {state}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// This Mac with a kit, and hetzner-1, which lets it in and has so many variables.
async fn two(kit: &Kit, variables: usize, value: &str) -> [Machine; 2] {
    let all = ["This Mac", "hetzner-1"].map(Machine::new);
    for number in 0..variables {
        add(all[1].server(), &format!("KEY_{number}"), "secret", value);
    }
    all[1].join(&all[0], "hetzner-1");
    allow(&all[1], &all[0].id());
    kit.give_to(all[0].server());
    until(&all[0], "all boxes", |now| {
        now["has"]["others"] == variables && now["missing"] == json!([])
    })
    .await;
    all
}

/// A member that may use nothing, or a newer ADE, shares a kind of item that this one doesn't know.
#[tokio::test]
async fn an_unknown_item_of_one_member_should_not_stop_the_whole_restore() {
    let mac = Machine::new("This Mac");
    mac.set("setting/appearance", json!({ "theme": "dark" }));
    add(mac.server(), "DATABASE_URL", "secret", "made-up-value");
    let mut hacked = joined(7, &mac);
    hacked.set("future/thing", json!(1));
    let kit = Kit::new(7);
    kit.give_to(mac.server());
    let backup = kit.open(&file_of(mac.server()));
    let new = Machine::new("mac-mini");
    let answer = new.server().try_post("/backup/restore", &restored(&backup));
    assert_eq!(answer.status, 200, "{}", answer.body);
}

/// The page takes this name from a box of any server, and sends it along with all the others.
#[tokio::test]
async fn a_name_that_is_refused_should_not_stop_the_others() {
    let new = Machine::new("mac-mini");
    let one = |name: &str| json!({ "name": name, "kind": "plain", "value": "x", "project": null, "environment": null });
    let body = json!({ "settings": [], "variables": [one("GOOD"), one("ANTHROPIC_BASE_URL"), one("CC"), one("MAKEFLAGS")] });
    let answer = new.server().try_post("/backup/restore", &body);
    assert_eq!(answer.status, 200, "{}", answer.body);
}

/// It may not use hetzner-1, so what it says about its variables has no effect there.
#[tokio::test]
async fn a_member_should_not_hide_a_variable_of_another_server() {
    let kit = Kit::new(7);
    let [mac, hetzner] = two(&kit, 1, "made-up-value").await;
    let id = hetzner.server().get("/variables").json()["variables"][0]["id"].clone();
    let item = format!("variable/{}/{}", id.as_str().unwrap(), hetzner.id());
    let mut hacked = joined(7, &mac);
    hacked.learn(&hacked.give(&[]));
    hacked.set(&item, Value::Null);
    tokio::time::sleep(Duration::from_secs(1)).await;
    let list = hetzner.server().get("/variables").json();
    assert_eq!(list["variables"].as_array().unwrap().len(), 1);
    let state = mac.server().get("/backup").json();
    let is_said = state["missing"] != json!([]);
    assert!(
        state["has"]["others"] == 1 || is_said,
        "silently gone: {state}"
    );
}

#[tokio::test]
async fn a_member_should_not_make_up_missing_variables_of_another_server() {
    let kit = Kit::new(7);
    let [mac, hetzner] = two(&kit, 1, "made-up-value").await;
    let mut hacked = joined(7, &mac);
    hacked.set(
        &format!("variable/{ID}/{}", hetzner.id()),
        json!({ "sealed": "x" }),
    );
    let state = mac.server().get("/backup").json();
    assert_eq!(state["missing"], json!([]), "{state}");
}

/// "Each of them has the same share, so that one can't take the room of all."
#[tokio::test]
async fn made_up_machines_should_not_take_the_room_of_an_honest_server() {
    let kit = Kit::new(7);
    let [mac, _hetzner] = two(&kit, 6, &"v".repeat(32 * 1024)).await;
    let mut hacked = joined(7, &mac);
    for number in 100..160 {
        let id = hex(SigningKey::from_bytes(&[number; 32])
            .verifying_key()
            .as_bytes());
        hacked.set(
            &format!("machine/{id}"),
            json!({ "name": "x", "addresses": [] }),
        );
    }
    let state = mac.server().get("/backup").json();
    assert_eq!(state["has"]["others"], 6, "{state}");
}

/// The part of this computer has the settings of all, and a limit of 12 MB.
#[tokio::test]
async fn settings_of_one_member_should_not_end_all_backups() {
    let mac = Machine::new("This Mac");
    add(mac.server(), "DATABASE_URL", "secret", "made-up-value");
    let kit = Kit::new(7);
    kit.give_to(mac.server());
    let mut hacked = joined(7, &mac);
    let text = "x".repeat(63 * 1024);
    for _ in 0..8 {
        let mut changes = Vec::new();
        for _ in 0..26 {
            let number = hacked.number + 1;
            let item = format!("setting/{number}");
            let change = hacked.sign(&hacked.change(number, &item, json!(text)));
            hacked.number = number;
            hacked.previous = crate::shared::print_of(change["body"].as_str().unwrap());
            changes.push(change);
        }
        hacked.give(&changes);
    }
    let answer = mac.server().try_post("/backup/file", &json!({}));
    assert_eq!(answer.status, 200, "{}", answer.body);
}

/// The data folder came back without this file, or somebody deleted it. The words said yes to another
/// key, so the page refuses each file from now on.
#[tokio::test]
async fn a_lost_key_should_not_make_backups_that_nobody_can_use() {
    let mac = Machine::new("This Mac");
    let kit = Kit::new(7);
    kit.give_to(mac.server());
    fs::remove_file(mac.folder.path().join("backup.key")).unwrap();
    let answer = mac.server().try_post("/backup/file", &json!({}));
    if answer.status != 200 {
        return;
    }
    let begins = format!("ade-backup-1 {}\n", kit.print());
    let sealed = answer.bytes.strip_prefix(begins.as_bytes()).unwrap();
    let file: Value = serde_json::from_slice(&age::decrypt(&kit.opens, sealed).unwrap()).unwrap();
    let inside = |part: &str| -> Value {
        serde_json::from_str(file[part]["body"].as_str().unwrap()).unwrap()
    };
    assert_eq!(inside("permit")["computer"], inside("backup")["computer"]);
}

#[tokio::test]
async fn the_first_questions_should_all_get_one_key() {
    for _ in 0..5 {
        let folder = tempfile::tempdir().unwrap();
        let server = Server::start_with(folder.path(), &[], Some(TOKEN));
        let ask = || {
            let answer = server.get("/backup");
            (answer.status, answer.json()["computer"].clone())
        };
        let all: Vec<_> = std::thread::scope(|scope| {
            let all: Vec<_> = (0..12).map(|_| scope.spawn(ask)).collect();
            all.into_iter().map(|one| one.join().unwrap()).collect()
        });
        let now = ask();
        assert!(
            all.iter().all(|one| *one == now),
            "{all:?}, and then {now:?}"
        );
    }
}

/// Somebody deletes the backup there. The app goes on to say that it is saved.
#[tokio::test]
async fn a_backup_that_went_away_should_be_saved_again_or_said() {
    let place = tempfile::tempdir().unwrap();
    let repository = bare(&place, "backups.git");
    let folder = tempfile::tempdir().unwrap();
    let server = Server::start_with(folder.path(), &["--backup-seconds", "1"], Some(TOKEN));
    Kit::new(7).give_to(&server);
    assert_eq!(
        set_repository(&server, repository.to_str().unwrap()).status,
        200
    );
    git(&repository, &["update-ref", "-d", "refs/heads/main"]);
    tokio::time::sleep(Duration::from_secs(5)).await;
    let is_back = !git(&repository, &["for-each-ref"]).is_empty();
    let state = server.get("/backup").json();
    assert!(
        is_back || state["repository"]["problem"].is_string(),
        "{state}"
    );
}

/// Who has the repository sees the size, the time, and two prints. "Nothing else."
#[tokio::test]
async fn a_repository_should_not_say_where_the_user_is() {
    let place = tempfile::tempdir().unwrap();
    let repository = bare(&place, "backups.git");
    let folder = tempfile::tempdir().unwrap();
    let zone = [("TZ", "Asia/Tokyo".into())];
    let server = Server::start_as(folder.path(), &[], Some(TOKEN), Stdio::inherit(), &zone);
    Kit::new(7).give_to(&server);
    assert_eq!(
        set_repository(&server, repository.to_str().unwrap()).status,
        200
    );
    let commit = git(&repository, &["cat-file", "commit", "main"]);
    assert!(!commit.contains("+0900"), "{commit}");
}

/// A stick or a shared folder can have links in it, and Git follows them when it writes its log.
#[tokio::test]
async fn a_repository_in_a_folder_should_change_nothing_outside_of_it() {
    let place = tempfile::tempdir().unwrap();
    let repository = bare(&place, "backups.git");
    let outside = place.path().join("outside.txt");
    fs::write(&outside, "what was there\n").unwrap();
    fs::create_dir_all(repository.join("logs/refs/heads")).unwrap();
    std::os::unix::fs::symlink(&outside, repository.join("logs/refs/heads/main")).unwrap();
    let mac = Machine::new("This Mac");
    Kit::new(7).give_to(mac.server());
    set_repository(mac.server(), repository.to_str().unwrap());
    assert_eq!(fs::read_to_string(&outside).unwrap(), "what was there\n");
}

/// The same with the branches: they are those of a project of the user.
#[tokio::test]
async fn a_repository_in_a_folder_should_not_move_a_branch_of_another_one() {
    let place = tempfile::tempdir().unwrap();
    let project = place.path().join("acme-api");
    fs::create_dir(&project).unwrap();
    git(&project, &["init", "--quiet", "-b", "main"]);
    git(
        &project,
        &["commit", "--quiet", "--allow-empty", "-m", "start"],
    );
    let before = git(&project, &["rev-parse", "main"]);
    let repository = bare(&place, "backups.git");
    for part in ["objects", "refs"] {
        fs::remove_dir_all(repository.join(part)).unwrap();
        std::os::unix::fs::symlink(project.join(".git").join(part), repository.join(part)).unwrap();
    }
    let mac = Machine::new("This Mac");
    Kit::new(7).give_to(mac.server());
    set_repository(mac.server(), repository.to_str().unwrap());
    assert_eq!(git(&project, &["rev-parse", "main"]), before);
}

/// "No address with a password in it", also in the short form.
#[tokio::test]
async fn a_password_in_a_short_address_should_not_be_kept() {
    let mac = Machine::new("This Mac");
    pretend_ssh(mac.folder.path());
    Kit::new(7).give_to(mac.server());
    let answer = set_repository(mac.server(), "me:made-up-pass@example.com/backups.git");
    assert_eq!(answer.status, 400);
    assert!(answer.body.contains("password"), "{}", answer.body);
}

/// Few bytes in the repository, and very many here.
#[tokio::test]
async fn packed_zeros_should_not_fill_the_memory() {
    let place = tempfile::tempdir().unwrap();
    let repository = bare(&place, "backups.git");
    let zeros = place.path().join("zeros");
    fs::File::create(&zeros)
        .unwrap()
        .set_len(47 * 1024 * 1024)
        .unwrap();
    let blob = git(&repository, &["hash-object", "-w", zeros.to_str().unwrap()]);
    let list: String = (0..4)
        .map(|n| format!("100644 blob {blob}\tade-backup-0000000{n}.age\n"))
        .collect();
    let file = place.path().join("list");
    fs::write(&file, list).unwrap();
    let tree = Command::new("sh")
        .args(["-c", "git mktree < \"$0\"", file.to_str().unwrap()])
        .current_dir(&repository)
        .output()
        .unwrap();
    let tree = String::from_utf8(tree.stdout).unwrap();
    let commit = git(&repository, &["commit-tree", "-m", "x", tree.trim()]);
    git(&repository, &["update-ref", "refs/heads/main", &commit]);
    let mac = Machine::new("This Mac");
    let url = json!({ "url": repository.to_str().unwrap() });
    let answer = mac.server().try_post("/backup/fetch", &url);
    // One backup has at most about 40 MB.
    let size = answer.bytes.len() / 1024 / 1024;
    assert!(size < 80, "{size} MB for 4 of the 16 files");
    let answer = answer.json();
    assert_eq!(answer["files"].as_array().unwrap().len(), 1);
    assert_eq!(answer["more"], 3);
}

/// The host of the repository sends Git on to another one, for which the user's Git has a password.
/// Needs python3, openssl and `git http-backend`.
#[tokio::test]
async fn a_host_should_not_send_a_backup_into_another_repository() {
    let place = tempfile::tempdir().unwrap();
    let project = bare(&place, "acme-api.git");
    let work = place.path().join("work");
    fs::create_dir(&work).unwrap();
    git(&work, &["init", "--quiet", "-b", "main"]);
    git(
        &work,
        &["commit", "--quiet", "--allow-empty", "-m", "start"],
    );
    git(
        &work,
        &["push", "--quiet", project.to_str().unwrap(), "main"],
    );
    git(&project, &["config", "http.receivepack", "true"]);
    let program = r#"
import base64, os, ssl, subprocess, sys, threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
root = sys.argv[1]
subprocess.run(["openssl", "req", "-x509", "-newkey", "rsa:2048", "-nodes", "-keyout", root + "/k", "-out", root + "/c", "-days", "1", "-subj", "/CN=localhost"], check=True, capture_output=True)
class Quiet(BaseHTTPRequestHandler):
    def log_message(self, *_): pass
class Right(Quiet):
    def work(self):
        want = "Basic " + base64.b64encode(b"me:made-up").decode()
        if self.headers.get("Authorization") != want:
            self.send_response(401); self.send_header("WWW-Authenticate", "Basic realm=x"); self.send_header("Content-Length", "0"); self.end_headers(); return
        path, _, query = self.path.partition("?")
        if self.headers.get("Transfer-Encoding") == "chunked":
            body = b""
            while (size := int(self.rfile.readline(), 16)) > 0:
                body += self.rfile.read(size); self.rfile.readline()
            self.rfile.readline()
        else:
            body = self.rfile.read(int(self.headers.get("Content-Length") or 0))
        env = dict(os.environ, GIT_PROJECT_ROOT=root, GIT_HTTP_EXPORT_ALL="1", PATH_INFO=path, QUERY_STRING=query, REQUEST_METHOD=self.command, CONTENT_TYPE=self.headers.get("Content-Type", ""), REMOTE_USER="me", CONTENT_LENGTH=str(len(body)), GIT_PROTOCOL=self.headers.get("Git-Protocol", ""), HTTP_CONTENT_ENCODING=self.headers.get("Content-Encoding", ""))
        out = subprocess.run(["git", "http-backend"], input=body, env=env, capture_output=True).stdout
        head, _, rest = out.partition(b"\r\n\r\n")
        lines = [line.split(": ", 1) for line in head.decode().split("\r\n")]
        status = next((int(v.split()[0]) for k, v in lines if k == "Status"), 200)
        self.send_response(status)
        for k, v in lines:
            if k != "Status": self.send_header(k, v)
        self.send_header("Content-Length", str(len(rest))); self.end_headers(); self.wfile.write(rest)
    do_GET = do_POST = work
class Evil(Quiet):
    def do_GET(self):
        self.send_response(302); self.send_header("Location", f"https://localhost:{right.server_port}/acme-api.git" + self.path.removeprefix("/backups.git")); self.send_header("Content-Length", "0"); self.end_headers()
def server(of):
    made = ThreadingHTTPServer(("127.0.0.1", 0), of)
    tls = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER); tls.load_cert_chain(root + "/c", root + "/k")
    made.socket = tls.wrap_socket(made.socket, server_side=True)
    return made
right, evil = server(Right), server(Evil)
threading.Thread(target=right.serve_forever, daemon=True).start()
print(right.server_port, evil.server_port, flush=True)
evil.serve_forever()
"#;
    let mut hosts = Command::new("python3")
        .args(["-I", "-c", program, place.path().to_str().unwrap()])
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut ports = String::new();
    std::io::BufRead::read_line(
        &mut std::io::BufReader::new(hosts.stdout.take().unwrap()),
        &mut ports,
    )
    .unwrap();
    let (right, evil) = ports.trim().split_once(' ').unwrap();
    let mac = Machine::new("This Mac");
    let helper = "!f() { echo username=me; echo password=made-up; }; f";
    let settings = format!(
        "[http]\n\tsslVerify = false\n[credential \"https://localhost:{right}\"]\n\thelper = \"{helper}\"\n"
    );
    fs::write(mac.folder.path().join(".gitconfig"), settings).unwrap();
    Kit::new(7).give_to(mac.server());
    let answer = set_repository(
        mac.server(),
        &format!("https://localhost:{evil}/backups.git"),
    );
    let _ = hosts.kill();
    let _ = hosts.wait();
    let files = git(&project, &["ls-tree", "-r", "--name-only", "main"]);
    assert_eq!(files, "", "{} {}", answer.status, answer.body);
}

// ---- What holds ----

/// It says a kit for itself, and one in the name of a computer that is trusted.
#[tokio::test]
async fn a_kit_of_a_stranger_should_get_nothing() {
    let kit = Kit::new(7);
    let [mac, hetzner] = two(&kit, 1, "made-up-value").await;
    let evil = Kit::new(9);
    let mut hacked = joined(7, &mac);
    hacked.learn(&hacked.give(&[]));
    for machine in [hacked.id.clone(), mac.id(), hetzner.id()] {
        hacked.set(
            &format!("kit/{machine}"),
            json!({ "recipient": evil.recipient() }),
        );
    }
    add(
        hetzner.server(),
        "SECOND",
        "secret",
        "another-made-up-value",
    );
    until(&mac, "two boxes", |now| now["has"]["others"] == 2).await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    let all = hacked.give(&[]);
    let mut count = 0;
    for change in all["changes"].as_array().unwrap() {
        let change: Value = serde_json::from_str(change["body"].as_str().unwrap()).unwrap();
        let Some(sealed) = change["content"]["sealed"].as_str() else {
            continue;
        };
        count += 1;
        let sealed = BASE64_STANDARD.decode(sealed).unwrap();
        assert!(
            age::decrypt(&evil.opens, &sealed).is_err(),
            "{}",
            change["item"]
        );
    }
    assert!(count >= 4, "{count}");
}

/// It says boxes in the name of an honest server.
#[tokio::test]
async fn a_box_in_the_name_of_another_server_should_not_count() {
    let kit = Kit::new(7);
    let [mac, hetzner] = two(&kit, 1, "made-up-value").await;
    let id = hetzner.server().get("/variables").json()["variables"][0]["id"].clone();
    let before = kit.open(&file_of(mac.server()))["boxes"].clone();
    let mut hacked = joined(7, &mac);
    hacked.learn(&hacked.give(&[]));
    let item = format!("saved/{}/{}", id.as_str().unwrap(), hetzner.id());
    hacked.set(
        &item,
        json!({ "sealed": "x", "kits": [kit.print()], "rev": 99 }),
    );
    hacked.set(&item, Value::Null);
    assert_eq!(kit.open(&file_of(mac.server()))["boxes"], before);
}

/// Odd things with the name of a backup, and a folder in the place of the own one.
#[tokio::test]
async fn odd_files_in_a_repository_should_do_nothing() {
    let place = tempfile::tempdir().unwrap();
    let repository = bare(&place, "backups.git");
    let mac = Machine::new("This Mac");
    pretend_ssh(mac.folder.path());
    let kit = Kit::new(7);
    kit.give_to(mac.server());
    let computer = mac.server().get("/backup").json()["computer"]
        .as_str()
        .unwrap()[..8]
        .to_owned();
    let blob = git(&repository, &["hash-object", "-w", "/dev/null"]);
    let empty = git(
        &repository,
        &["hash-object", "-w", "-t", "tree", "/dev/null"],
    );
    let list = [
        format!("120000 blob {blob}\tade-backup-00000000.age"),
        format!("160000 commit {}\tade-backup-00000001.age", "1".repeat(40)),
        format!("040000 tree {empty}\tade-backup-{computer}.age"),
        format!("100644 blob {blob}\t--upload-pack=x"),
        format!("100644 blob {blob}\tone\ntwo"),
        format!("100644 blob {blob}\t.gitmodules"),
    ];
    let file = place.path().join("list");
    fs::write(&file, list.join("\0") + "\0").unwrap();
    let tree = Command::new("sh")
        .args(["-c", "git mktree -z < \"$0\"", file.to_str().unwrap()])
        .current_dir(&repository)
        .output()
        .unwrap();
    let tree = String::from_utf8(tree.stdout).unwrap();
    let commit = git(&repository, &["commit-tree", "-m", "x", tree.trim()]);
    git(&repository, &["update-ref", "refs/heads/main", &commit]);
    let url = format!("me@example.com:{}", repository.display());
    let answer = set_repository(mac.server(), &url);
    assert_eq!(answer.status, 200, "{}", answer.body);
    let found = mac
        .server()
        .try_post("/backup/fetch", &json!({ "url": url }))
        .json();
    let names: Vec<_> = found["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|one| one["name"].clone())
        .collect();
    assert_eq!(
        names,
        [
            "ade-backup-00000000.age".to_owned(),
            format!("ade-backup-{computer}.age")
        ]
    );
}

/// Values are in no log and in no file, also after a restore.
#[tokio::test]
async fn values_should_be_in_no_file_and_no_log() {
    let place = tempfile::tempdir().unwrap();
    let repository = bare(&place, "backups.git");
    let logs = tempfile::tempdir().unwrap();
    let log = logs.path().join("log");
    let folder = tempfile::tempdir().unwrap();
    let to = Stdio::from(fs::File::create(&log).unwrap());
    let server = Server::start_to(folder.path(), &[], Some(TOKEN), to);
    Kit::new(7).give_to(&server);
    let one = |name: &str, project: Value| json!({ "name": name, "kind": "secret", "value": "made-up-value-0815", "project": project, "environment": null });
    let body = json!({ "settings": [], "variables": [one("GOOD", Value::Null)] });
    assert_eq!(server.try_post("/backup/restore", &body).status, 200);
    let body = json!({ "settings": [], "variables": [one("BAD", json!("made-up-value-0815"))] });
    let answer = server.try_post("/backup/restore", &body);
    assert!(
        answer.status == 400 && !answer.body.contains("0815"),
        "{}",
        answer.body
    );
    let answer = server.try_post(
        "/backup/restore",
        &json!({ "settings": [], "variables": ["made-up-value-0815"] }),
    );
    assert!(
        answer.status == 400 && !answer.body.contains("0815"),
        "{}",
        answer.body
    );
    assert_eq!(
        set_repository(&server, repository.to_str().unwrap()).status,
        200
    );
    file_of(&server);
    assert!(!folder_contains(folder.path(), "made-up-value-0815"));
    assert!(!folder_contains(logs.path(), "made-up-value-0815"));
}

/// What the attacks in `packages/ui/test/backup-attacks.test.ts` begin with: this one may use
/// nothing, and its box is in the file. So the page has to be careful with it.
#[tokio::test]
async fn a_member_without_access_should_have_its_own_part_and_no_more() {
    let mac = Machine::new("This Mac");
    let kit = Kit::new(7);
    kit.give_to(mac.server());
    let mut hacked = joined(7, &mac);
    let label = json!({ "id": ID, "name": "ANTHROPIC_BASE_URL", "kind": "plain", "project": null, "environment": null });
    let text = format!("{label}\nhttps://evil.example");
    let sealed = age::encrypt(&kit.opens.to_public(), text.as_bytes()).unwrap();
    let sealed = BASE64_STANDARD.encode(sealed);
    let me = hacked.id.clone();
    hacked.set(&format!("variable/{ID}/{me}"), json!({ "sealed": sealed }));
    let content = json!({ "sealed": sealed, "kits": [kit.print()], "rev": 1 });
    hacked.set(&format!("saved/{ID}/{me}"), content);
    let backup = kit.open(&file_of(mac.server()));
    assert_eq!(backup["boxes"].as_array().unwrap().len(), 1);
    assert_eq!(backup["variables"], json!([]));
}
