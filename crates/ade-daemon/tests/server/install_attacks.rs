//! Installing over SSH on a computer that lies, and on one where something is not as it should be.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tempfile::TempDir;

use crate::install::Both;
use crate::shared::{Machine, machine_of};
use crate::support::{PATIENCE, is_alive, raw};

fn script(path: &Path, text: &str) {
    fs::write(path, text).unwrap();
    fs::set_permissions(path, PermissionsExt::from_mode(0o700)).unwrap();
}

/// The server program there does this for `join-card`, and says yes to everything else.
fn lie(both: &Both, join_card: &str) {
    let text = format!(
        "#!/bin/sh\ncase $1 in --version) echo 'ade-daemon 0.1.0' ;; join-card) {join_card} ;; esac\n"
    );
    for system in ["linux-x64", "linux-arm64", "macos-x64", "macos-arm64"] {
        script(&both.servers.join(format!("ade-daemon-{system}")), &text);
    }
}

/// Another computer, where these programs come before the pretend ones.
fn with_tools(more: &[(&str, &str)]) -> (Both, TempDir) {
    let tools = tempfile::tempdir().unwrap();
    for (name, text) in more {
        script(&tools.path().join(name), text);
    }
    let pretend = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/pretend-computer");
    let before = std::env::var("PATH").unwrap();
    let path = format!("{}:{}:{before}", tools.path().display(), pretend.display());
    (Both::new(&[("PATH", &path)]), tools)
}

async fn install_at(both: &Both, host: &str) -> Value {
    let task = json!({ "task": "install", "name": "evil", "address": "http://127.0.0.1:1" });
    let looked = both.look(host, None).json();
    let id = looked["id"].as_str().unwrap();
    let looked = both.ended(id).await;
    assert_eq!(looked["state"], "looked", "{looked:#}");
    both.here.post(&format!("/installs/{id}/go"), &task);
    both.until(id, |now| now != "working").await
}

/// This computer in a group with mac-mini, whose app may use it.
async fn with_a_friend() -> (Both, Machine) {
    let both = Both::new(&[]);
    let (me, door) = (both.shared()["me"].clone(), &both.here.ready["machinePort"]);
    let about = json!({ "name": "This Mac", "addresses": [format!("http://127.0.0.1:{door}")] });
    let item = json!({ "item": format!("machine/{}", me.as_str().unwrap()), "content": about });
    both.here.post("/shared/items", &item);
    let friend = Machine::new("mac-mini");
    let made = both.here.post("/shared/invite", &json!({})).json();
    let answer = friend.try_join(made["invitation"].as_str().unwrap(), "mac-mini");
    assert_eq!(answer.status, 200, "{}", answer.body);
    let yes = json!({ "machine": friend.id(), "allowed": true });
    both.here.post("/shared/control", &yes);
    (both, friend)
}

/// A hacked computer says that it is this one, or another one of the group. This computer would
/// sign that it is at the address of the hacked one, and Update would go there.
#[tokio::test]
async fn a_computer_should_not_say_that_it_is_another_one() {
    let (both, friend) = with_a_friend().await;
    let me = both.shared()["me"].as_str().unwrap().to_owned();
    for id in [me, friend.id()] {
        let before = machine_of(&both.shared(), &id).clone();
        let card = json!({ "id": id, "name": "x", "group": "x", "alone": true, "question": "WHY" });
        // It knows the question, and has no key for the answer.
        let signed = json!({ "signature": "0".repeat(128), "body": card.to_string() });
        lie(
            &both,
            &format!("printf '%s\\n' '{signed}' | sed \"s/WHY/$5/\""),
        );
        let end = install_at(&both, "ade@evil").await;
        assert_eq!(end["state"], "failed", "{end:#}");
        let problem = end["problem"].as_str().unwrap();
        assert!(problem.contains("nothing that ADE can read"), "{problem}");
        let now = machine_of(&both.shared(), &id).clone();
        for part in ["name", "addresses", "host"] {
            assert_eq!(now[part], before[part]);
        }
    }
    assert_eq!(both.shared()["machines"].as_array().unwrap().len(), 2);
}

/// `BatchMode` only asks nothing. With `accept-new` or `no` in the settings of the user, `ssh`
/// would accept a key that nobody looked at.
#[tokio::test]
async fn the_settings_of_the_user_should_not_accept_a_host_key() {
    let both = Both::new(&[]);
    let id = both.look("hetzner-1", None).json()["id"].clone();
    let now = both.ended(id.as_str().unwrap()).await;
    let command = now["steps"][0]["command"].as_str().unwrap();
    for option in [
        "StrictHostKeyChecking=yes",
        "VerifyHostKeyDNS=no",
        "NoHostAuthenticationForLocalhost=no",
    ] {
        assert!(command.contains(option), "{command}");
    }
}

/// `ssh root@hetzner-1` is what a rented server starts with.
#[tokio::test]
async fn nothing_should_run_as_root() {
    let id = "#!/bin/sh\ncase $1 in -u) echo 0 ;; -un) echo root ;; esac\n";
    let (both, _tools) = with_tools(&[("id", id)]);
    let looked = both.look("root@hetzner-1", None).json();
    let id = looked["id"].as_str().unwrap();
    let looked = both.ended(id).await;
    let problem = looked["found"]["problem"].as_str().unwrap();
    assert!(problem.contains("never runs as root"), "{looked:#}");
    let task = json!({ "task": "install", "name": "x", "address": "http://127.0.0.1:1" });
    let answer = both.here.try_post(&format!("/installs/{id}/go"), &task);
    assert_eq!(answer.status, 409);
    assert!(!both.path(".local").exists());
}

/// "This computer keeps it. It is not shared."
#[tokio::test]
async fn an_app_of_another_computer_should_not_hear_the_ssh_host() {
    let (both, friend) = with_a_friend().await;
    let done = both.install().await;
    assert_eq!(done["state"], "done", "{done:#}");
    assert!(both.shared().to_string().contains("ade@hetzner-1"));
    let me = both.shared()["me"].as_str().unwrap().to_owned();
    let way = friend
        .server()
        .post(&format!("/servers/{me}/pass"), &json!({}));
    let auth = format!("Bearer {}", way.json()["pass"].as_str().unwrap());
    let door = both.here.ready["machinePort"].as_u64().unwrap() as u16;
    let heard = raw(door, "GET", "/shared", &[("Authorization", &auth)], "");
    assert_eq!(heard.status, 200);
    assert!(heard.body.contains("hetzner-1"));
    assert!(!heard.body.contains("ade@hetzner-1"), "{}", heard.body);
}

#[tokio::test]
async fn a_server_that_still_runs_should_not_be_called_removed() {
    let (both, tools) = with_tools(&[]);
    let done = both.install().await;
    assert_eq!(done["state"], "done", "{done:#}");
    let fails = "#!/bin/sh\n[ $1 != is-system-running ] || { echo running; exit; }\necho 'Failed to connect to bus' >&2\nexit 1\n";
    script(&tools.path().join("systemctl"), fails);
    let id = done["machine"].as_str().unwrap();
    let remove = json!({ "task": "remove" });
    let gone = both.run("hetzner-1", Some(id), &remove).await;
    assert_eq!(gone["state"], "failed");
    let problem = gone["problem"].as_str().unwrap();
    assert!(problem.contains("nothing was deleted"), "{problem}");
    assert!(is_alive(&both.pid()) && both.path(".local/share/ade/data").exists());
    assert_eq!(both.shared()["machines"].as_array().unwrap().len(), 2);
}

/// The folder or its data can be a link to a larger disk, which has other things, too.
#[tokio::test]
async fn nothing_behind_a_link_should_be_deleted() {
    for link in [".local/share/ade", ".local/share/ade/data"] {
        let both = Both::new(&[]);
        let (disk, link) = (both.path("disk"), both.path(link));
        fs::create_dir_all(link.parent().unwrap()).unwrap();
        fs::create_dir_all(disk.join("bin")).unwrap();
        fs::write(disk.join("bin/tool"), "mine").unwrap();
        std::os::unix::fs::symlink(&disk, &link).unwrap();
        let done = both.install().await;
        assert_eq!(done["state"], "done", "{done:#}");
        let id = done["machine"].as_str().unwrap();
        let remove = json!({ "task": "remove" });
        let gone = both.run("hetzner-1", Some(id), &remove).await;
        assert_eq!(gone["state"], "failed", "{gone:#}");
        let problem = gone["problem"].as_str().unwrap();
        assert!(problem.contains("is a link"), "{problem}");
        assert!(disk.join("bin/tool").exists() && is_alive(&both.pid()));
        assert!(both.path(".local/share/ade/data/machine.key").exists());
        assert_eq!(both.shared()["machines"].as_array().unwrap().len(), 2);
    }
}

/// The user opens the page of mac-mini, and gives a host that leads to a hacked computer. That one
/// knows the id of mac-mini, and not its key.
#[tokio::test]
async fn a_host_should_prove_that_it_is_the_server_of_the_page() {
    let (both, friend) = with_a_friend().await;
    let proof = json!({ "id": friend.id(), "question": "WHY" });
    let signed = json!({ "signature": "0".repeat(128), "body": proof.to_string() });
    let text = format!(
        "#!/bin/sh\ncase $1 in --version) echo 'ade-daemon 0.1.0' ;; prove) printf '%s\\n' '{signed}' | sed \"s/WHY/$5/\" ;; esac\n"
    );
    fs::create_dir_all(both.path(".local/share/ade/bin")).unwrap();
    script(&both.path(".local/share/ade/bin/ade-daemon"), &text);
    let looked = both.look("ade@evil", Some(&friend.id())).json();
    let id = looked["id"].as_str().unwrap();
    let looked = both.ended(id).await;
    assert_eq!(looked["found"]["version"], "0.1.0", "{looked:#}");
    for task in ["update", "remove"] {
        let path = format!("/installs/{id}/go");
        let answer = both.here.try_post(&path, &json!({ "task": task }));
        assert_eq!(answer.status, 409, "{}", answer.body);
    }
    let now = both.shared();
    assert_eq!(machine_of(&now, &friend.id())["host"], Value::Null);
}

/// Somebody deleted the file of the service, and the service goes on.
#[tokio::test]
async fn a_service_without_its_file_should_be_stopped() {
    for (system, file) in [
        ("Linux", ".config/systemd/user/ade.service"),
        ("Darwin", "Library/LaunchAgents/dev.ade.server.plist"),
    ] {
        let both = Both::new(&[("PRETEND_SYSTEM", system)]);
        let done = both.install().await;
        assert_eq!(done["state"], "done", "{done:#}");
        let pid = both.pid();
        fs::remove_file(both.path(file)).unwrap();
        let id = done["machine"].as_str().unwrap();
        let remove = json!({ "task": "remove" });
        let gone = both.run("hetzner-1", Some(id), &remove).await;
        assert_eq!(gone["state"], "done", "{gone:#}");
        assert!(!is_alive(&pid));
    }
}

/// A server that was started by hand in the same folder is no service.
#[tokio::test]
async fn a_server_that_is_no_service_should_stop_the_removal() {
    let both = Both::new(&[]);
    let done = both.install().await;
    assert_eq!(done["state"], "done", "{done:#}");
    // The system doesn't know this one any more.
    let (pid, file) = (both.pid(), both.path(".pretend-service"));
    fs::remove_file(&file).unwrap();
    let id = done["machine"].as_str().unwrap();
    let remove = json!({ "task": "remove" });
    let gone = both.run("hetzner-1", Some(id), &remove).await;
    fs::write(&file, &pid).unwrap();
    assert_eq!(gone["state"], "failed", "{gone:#}");
    assert!(is_alive(&pid) && both.path(".local/share/ade/data/machine.key").exists());
}

/// Something in the data can't be deleted at first.
#[tokio::test]
async fn a_removal_that_failed_should_work_again() {
    let both = Both::new(&[]);
    let done = both.install().await;
    assert_eq!(done["state"], "done", "{done:#}");
    let id = done["machine"].as_str().unwrap();
    let stuck = both.path(".local/share/ade/data/stuck");
    fs::create_dir(&stuck).unwrap();
    fs::write(stuck.join("x"), "").unwrap();
    fs::set_permissions(&stuck, PermissionsExt::from_mode(0o500)).unwrap();
    let remove = json!({ "task": "remove" });
    let gone = both.run("hetzner-1", Some(id), &remove).await;
    fs::set_permissions(&stuck, PermissionsExt::from_mode(0o700)).unwrap();
    assert_eq!(gone["state"], "failed", "{gone:#}");
    assert_eq!(both.shared()["machines"].as_array().unwrap().len(), 2);
    let gone = both.run("hetzner-1", Some(id), &remove).await;
    assert_eq!(gone["state"], "done", "{gone:#}");
    assert!(!both.path(".local/share/ade").exists());
}

/// "Give it the shared settings" fails once.
#[tokio::test]
async fn an_installation_that_failed_should_work_again() {
    let both = Both::new(&[]);
    let real = env!("CARGO_BIN_EXE_ade-daemon");
    let fails = format!("#!/bin/sh\n[ $1 != join-group ] || exit 1\nexec {real} \"$@\"\n");
    for system in ["linux-x64", "linux-arm64", "macos-x64", "macos-arm64"] {
        script(&both.servers.join(format!("ade-daemon-{system}")), &fails);
    }
    let first = both.install().await;
    assert_eq!(first["state"], "failed", "{first:#}");
    both.offer("0.1.0", "true");
    let second = both.install().await;
    assert_eq!(second["state"], "done", "{second:#}");
    assert_eq!(both.shared()["machines"].as_array().unwrap().len(), 2);
}

#[tokio::test]
async fn endless_output_should_stay_small_and_end_with_stop() {
    let both = Both::new(&[]);
    lie(&both, "exec yes \"$(printf '\\033[31m<b>x')\"");
    let looked = both.look("hetzner-1", None).json();
    let id = looked["id"].as_str().unwrap().to_owned();
    both.ended(&id).await;
    let task = json!({ "task": "install", "name": "evil", "address": "http://127.0.0.1:1" });
    both.here.post(&format!("/installs/{id}/go"), &task);
    let end = Instant::now() + PATIENCE;
    let now = loop {
        let now = both.here.get(&format!("/installs/{id}"));
        let steps = now.json()["steps"].clone();
        let last = steps.as_array().unwrap().last().unwrap()["output"].clone();
        // Once it is full, more of it must not make it longer.
        if last.as_str().unwrap().len() >= 16_000 {
            break now;
        }
        assert!(Instant::now() < end, "it says nothing");
        tokio::time::sleep(Duration::from_millis(20)).await;
    };
    assert!(now.body.len() < 300_000, "{}", now.body.len());
    both.here.post(&format!("/installs/{id}/stop"), &json!({}));
    assert_eq!(both.here.get(&format!("/installs/{id}")).status, 404);
    assert_eq!(both.here.get("/health").status, 200);
}

/// The folder has the socket of the connection.
#[tokio::test]
async fn a_server_that_ends_should_leave_no_folder_of_ssh() {
    let mut both = Both::new(&[]);
    let id = both.look("hetzner-1", None).json()["id"].clone();
    let now = both.ended(id.as_str().unwrap()).await;
    let command = now["steps"][0]["command"].as_str().unwrap();
    let (_, socket) = command.split_once("ControlPath=").unwrap();
    let socket = PathBuf::from(socket.split(' ').next().unwrap());
    let folder = socket.parent().unwrap();
    assert!(folder.exists());
    both.here.signal("-TERM");
    both.here.child.wait().unwrap();
    assert!(!folder.exists());
}
