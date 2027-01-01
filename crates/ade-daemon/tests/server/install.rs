//! Installing over SSH. `docs/install.md` is the contract. The other computer is a pretend one: its
//! `ssh` runs each command here, with another home folder. See `tests/pretend-computer`.

use std::ffi::OsString;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Instant;

use serde_json::{Value, json};
use tempfile::TempDir;

use crate::shared::{count, machine_of};
use crate::support::{Answer, PATIENCE, Server, TOKEN, assert_ends, raw};

const PROGRAM: &str = env!("CARGO_BIN_EXE_ade-daemon");

/// This computer with its app's server, and another one that `ssh` reaches.
pub struct Both {
    pub here: Server,
    _data: TempDir,
    pub far: TempDir,
    /// Of the other server.
    pub port: u16,
    pub servers: PathBuf,
}

/// A server program that says to have this version. `start`: what it does as a server.
fn program(path: &Path, version: &str, start: &str) {
    let text = format!(
        "#!/bin/sh\n[ \"$1\" != --version ] || {{ echo 'ade-daemon {version}'; exit; }}\n\
         [ \"$1\" != --service ] || {start}\nexec {PROGRAM} \"$@\"\n"
    );
    fs::write(path, text).unwrap();
    fs::set_permissions(path, PermissionsExt::from_mode(0o700)).unwrap();
}

fn free_port() -> u16 {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.local_addr().unwrap().port()
}

impl Both {
    pub fn new(more: &[(&str, &str)]) -> Self {
        let tools = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/pretend-computer");
        let both = Self::with(&tools, free_port(), more);
        both.offer("0.1.0", "true");
        both
    }

    /// `tools` has the `ssh` that this computer uses.
    fn with(tools: &Path, port: u16, more: &[(&str, &str)]) -> Self {
        let (data, far) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let servers = far.path().join("servers");
        fs::create_dir(&servers).unwrap();
        let mut path = tools.as_os_str().to_owned();
        path.push(":");
        path.push(std::env::var_os("PATH").unwrap());
        let mut variables: Vec<(&str, OsString)> = vec![
            ("PATH", path),
            ("PRETEND_HOME", far.path().into()),
            ("PRETEND_PORT", port.to_string().into()),
        ];
        variables.extend(more.iter().map(|(name, value)| (*name, value.into())));
        let flags = [
            "--machine-port",
            "0",
            "--servers",
            servers.to_str().unwrap(),
        ];
        let logs = Stdio::inherit();
        Self {
            here: Server::start_as(data.path(), &flags, Some(TOKEN), logs, &variables),
            _data: data,
            far,
            port,
            servers,
        }
    }

    /// The program that the next installation sends.
    pub fn offer(&self, version: &str, start: &str) {
        for system in ["linux", "macos"] {
            for chip in ["x64", "arm64"] {
                let name = format!("ade-daemon-{system}-{chip}");
                program(&self.servers.join(name), version, start);
            }
        }
    }

    pub fn look(&self, host: &str, machine: Option<&str>) -> Answer {
        let body = json!({ "host": host, "machine": machine });
        self.here.try_post("/installs", &body)
    }

    /// Until it is not busy any more.
    pub async fn ended(&self, id: &str) -> Value {
        self.until(id, |now| !["looking", "working", "reaching"].contains(&now))
            .await
    }

    pub async fn until(&self, id: &str, is_so: impl Fn(&str) -> bool) -> Value {
        let end = Instant::now() + PATIENCE;
        loop {
            let now = self.here.get(&format!("/installs/{id}")).json();
            if is_so(now["state"].as_str().unwrap()) {
                return now;
            }
            assert!(Instant::now() < end, "it never ends: {now:#}");
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
    }

    /// Looks, and then does this.
    pub async fn run(&self, host: &str, machine: Option<&str>, task: &Value) -> Value {
        let looked = self.look(host, machine).json();
        let id = looked["id"].as_str().unwrap();
        let looked = self.ended(id).await;
        assert_eq!(looked["state"], "looked", "{looked:#}");
        let answer = self.here.try_post(&format!("/installs/{id}/go"), task);
        assert_eq!(answer.status, 200, "{}", answer.body);
        self.ended(id).await
    }

    pub async fn install(&self) -> Value {
        let address = format!("http://127.0.0.1:{}", self.port);
        let task = json!({ "task": "install", "name": "hetzner-1", "address": address });
        self.run("ade@hetzner-1", None, &task).await
    }

    pub fn shared(&self) -> Value {
        self.here.get("/shared").json()
    }

    pub fn path(&self, path: &str) -> PathBuf {
        self.far.path().join(path)
    }

    pub fn pid(&self) -> String {
        let pid = fs::read_to_string(self.path(".pretend-service")).unwrap();
        pid.trim().to_owned()
    }

    /// What the script did to the system there.
    pub fn commands(&self) -> String {
        fs::read_to_string(self.path(".pretend-commands")).unwrap()
    }
}

impl Drop for Both {
    fn drop(&mut self) {
        if self.path(".pretend-service").exists() {
            let _ = std::process::Command::new("kill").arg(self.pid()).status();
        }
    }
}

fn titles(install: &Value) -> Vec<&str> {
    let steps = install["steps"].as_array().unwrap().iter();
    steps.map(|step| step["title"].as_str().unwrap()).collect()
}

fn mode(path: &Path) -> u32 {
    fs::metadata(path).unwrap().permissions().mode() & 0o777
}

async fn a_server_should_come_and_go(system: &str, service: &str) {
    let both = Both::new(&[("PRETEND_SYSTEM", system)]);
    let looked = both.look("hetzner-1", None).json();
    let looked = both.ended(looked["id"].as_str().unwrap()).await;
    assert_eq!(looked["state"], "looked", "{looked:#}");
    assert!(looked["found"]["free"].as_u64().unwrap() > 0);
    assert!(looked["found"]["size"].as_u64().unwrap() > 0);
    assert_eq!(looked["found"]["version"], Value::Null);
    // Looking changes nothing.
    assert!(!both.path(".local").exists() && !both.path(service).exists());

    let done = both.install().await;
    assert_eq!(done["state"], "done", "{done:#}");
    let steps = [
        "Look",
        "Send the script",
        "Send the server",
        "Install",
        "Ask for its key",
        "Give it the shared settings",
        "Start",
    ];
    assert_eq!(titles(&done), steps);
    let id = done["machine"].as_str().unwrap().to_owned();
    let now = both.shared();
    let machine = machine_of(&now, &id);
    assert_eq!(
        [&machine["name"], &machine["host"]],
        ["hetzner-1", "ade@hetzner-1"]
    );
    assert_eq!(machine["control"], false);
    // The app here may use it now, and nobody else may read what is there.
    let way = both
        .here
        .try_post(&format!("/servers/{id}/pass"), &json!({}));
    assert_eq!(way.status, 200, "{}", way.body);
    let home = both.path(".local/share/ade");
    for private in [
        "",
        "data",
        "data/machine.key",
        "bin/ade-daemon",
        "install.sh",
    ] {
        assert_eq!(mode(&home.join(private)) & 0o077, 0, "{private}");
    }
    let log = fs::read_to_string(both.path(".pretend-log")).unwrap();
    assert!(
        log.contains("\"ready\":true") && !log.contains("token"),
        "{log}"
    );
    assert!(
        !fs::read_to_string(both.path(service))
            .unwrap()
            .contains("sudo")
    );

    // Once more changes nothing but the program.
    let first = both.pid();
    let again = both.install().await;
    assert_eq!(
        (&again["state"], &again["machine"]),
        (&json!("done"), &json!(id))
    );
    assert_ends(&first).await;
    assert_eq!(count(&both.shared()), 2);

    both.offer("9.9.9", "true");
    let newer = both
        .run("hetzner-1", Some(&id), &json!({ "task": "update" }))
        .await;
    assert_eq!(newer["state"], "done", "{newer:#}");
    assert!(!titles(&newer).contains(&"Ask for its key"));
    let now = both.look("hetzner-1", None).json();
    let now = both.ended(now["id"].as_str().unwrap()).await;
    assert_eq!(now["found"]["version"], "9.9.9");

    // One that doesn't start brings back the one before it.
    both.offer("10.0.0", "exit 1");
    let broken = both
        .run("hetzner-1", Some(&id), &json!({ "task": "update" }))
        .await;
    assert_eq!(broken["state"], "failed");
    let problem = broken["problem"].as_str().unwrap();
    assert!(
        problem.contains("The one before it runs again"),
        "{problem}"
    );
    let way = both
        .here
        .try_post(&format!("/servers/{id}/pass"), &json!({}));
    assert_eq!(way.status, 200, "{}", way.body);

    let last = both.pid();
    let gone = both
        .run("hetzner-1", Some(&id), &json!({ "task": "remove" }))
        .await;
    assert_eq!(gone["state"], "done", "{gone:#}");
    assert_ends(&last).await;
    assert!(!home.exists() && !both.path(service).exists());
    assert!(!both.path(".pretend-linger").exists());
    assert_eq!(count(&both.shared()), 1);
    assert!(!both.commands().contains("sudo"));
}

#[tokio::test]
async fn a_server_should_come_and_go_on_linux() {
    a_server_should_come_and_go("Linux", ".config/systemd/user/ade.service").await;
}

#[tokio::test]
async fn a_server_should_come_and_go_on_a_mac() {
    a_server_should_come_and_go("Darwin", "Library/LaunchAgents/dev.ade.server.plist").await;
}

#[tokio::test]
async fn each_problem_of_ssh_should_have_its_own_words() {
    let both = Both::new(&[]);
    for (host, words) in [
        ("unknown-key", "compare the fingerprint"),
        ("changed-key", "another key than the last time"),
        ("ade@password", "can't type a password"),
        ("nobody", "does not know a computer"),
    ] {
        let id = both.look(host, None).json()["id"].clone();
        let now = both.ended(id.as_str().unwrap()).await;
        assert_eq!(now["state"], "failed");
        assert!(now["problem"].as_str().unwrap().contains(words), "{now:#}");
        assert!(
            now["steps"][0]["command"]
                .as_str()
                .unwrap()
                .starts_with("ssh -T ")
        );
    }
    let wrong = both.look("-oProxyCommand=ls x", None);
    assert_eq!(wrong.status, 400, "{}", wrong.body);
    let gone = both.look("hetzner-1", Some("nobody"));
    assert_eq!(gone.status, 400, "{}", gone.body);
}

#[tokio::test]
async fn closing_should_end_the_command_that_runs() {
    let both = Both::new(&[]);
    let id = both.look("silent", None).json()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let is_silent = |line: &str| line.contains("sleep 600");
    let children = || {
        let children = std::process::Command::new("pgrep")
            .args(["-aP", &both.here.child.id().to_string()])
            .output();
        String::from_utf8(children.unwrap().stdout).unwrap()
    };
    let end = Instant::now() + PATIENCE;
    let pid = loop {
        if let Some(line) = children().lines().find(|line| is_silent(line)) {
            break line.split(' ').next().unwrap().to_owned();
        }
        assert!(Instant::now() < end, "ssh never ran");
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    };
    both.here.post(&format!("/installs/{id}/stop"), &json!({}));
    assert_ends(&pid).await;
    assert_eq!(both.here.get(&format!("/installs/{id}")).status, 404);
}

#[tokio::test]
async fn nothing_should_be_installed_when_only_an_administrator_can() {
    let both = Both::new(&[("PRETEND_NO_LINGER", "1")]);
    let now = both.install().await;
    assert_eq!(now["state"], "failed");
    let problem = now["problem"].as_str().unwrap();
    assert!(problem.contains("sudo loginctl enable-linger"), "{problem}");
    assert!(!both.path(".config").exists() && !both.path(".local/share/ade/bin").exists());
    assert_eq!(count(&both.shared()), 1);
}

#[tokio::test]
async fn another_computer_than_the_one_on_the_page_should_stay_as_it_is() {
    let (both, other) = (Both::new(&[]), Both::new(&[]));
    let done = both.install().await;
    let id = done["machine"].as_str().unwrap();
    // The user gives a host that leads to another server.
    assert_eq!(other.install().await["state"], "done");
    fs::remove_file(both.path(".local/share/ade/data/machine.key")).unwrap();
    fs::copy(
        other.path(".local/share/ade/data/machine.key"),
        both.path(".local/share/ade/data/machine.key"),
    )
    .unwrap();
    let looked = both.look("hetzner-1", Some(id)).json();
    let looked = both.ended(looked["id"].as_str().unwrap()).await;
    for task in ["update", "remove"] {
        let path = format!("/installs/{}/go", looked["id"].as_str().unwrap());
        let answer = both.here.try_post(&path, &json!({ "task": task }));
        assert_eq!(answer.status, 409);
        assert!(answer.body.contains("Another server"), "{}", answer.body);
    }
}

#[tokio::test]
async fn the_tailnet_should_be_read_and_never_changed() {
    let file = tempfile::NamedTempFile::new().unwrap();
    let peer = |name: &str, online: bool| json!({ "DNSName": format!("{name}.example.ts.net."), "OS": "linux", "Online": online });
    let both = Both::new(&[("PRETEND_TAILNET", file.path().to_str().unwrap())]);
    let all = json!({ "BackendState": "Running", "Peer": { "a": peer("homelab", false), "b": peer("hetzner-1", true) } });
    for (said, state, names) in [
        (all.to_string(), "ready", vec!["hetzner-1", "homelab"]),
        (
            json!({ "BackendState": "NeedsLogin" }).to_string(),
            "signed-out",
            vec![],
        ),
        (
            json!({ "BackendState": "Stopped" }).to_string(),
            "stopped",
            vec![],
        ),
        ("{".to_owned(), "unknown", vec![]),
        (String::new(), "stopped", vec![]),
    ] {
        fs::write(file.path(), &said).unwrap();
        let now = both.here.get("/tailnet").json();
        assert_eq!(now["state"], state, "{said}");
        let machines = now["machines"].as_array().unwrap().iter();
        let found: Vec<_> = machines.map(|one| one["name"].as_str().unwrap()).collect();
        assert_eq!(found, names);
    }
    let without = Both::new(&[("PATH", "/nonexistent")]);
    assert_eq!(without.here.get("/tailnet").json()["state"], "missing");
}

/// An app on another machine would get the `ssh` of this user.
#[tokio::test]
async fn only_the_app_on_this_computer_should_install() {
    let both = Both::new(&[]);
    let door = both.here.ready["machinePort"].as_u64().unwrap() as u16;
    let (done, here) = (both.install().await, both.shared()["me"].clone());
    let id = done["machine"].as_str().unwrap();
    let way = both
        .here
        .post(&format!("/servers/{id}/pass"), &json!({}))
        .json();
    let auth = format!("Bearer {}", way["pass"].as_str().unwrap());
    let headers = [("Authorization", auth.as_str())];
    // It works there, and has none of this.
    assert_eq!(raw(both.port, "GET", "/about", &headers, "").status, 200);
    for (method, path) in [
        ("GET", "/tailnet"),
        ("POST", "/installs"),
        ("GET", "/installs/x"),
        ("POST", "/installs/x/go"),
    ] {
        assert_eq!(
            raw(both.port, method, path, &headers, "{}").status,
            404,
            "{path}"
        );
        assert_eq!(raw(door, method, path, &[], "{}").status, 401, "{path}");
        assert_eq!(
            raw(both.here.port, method, path, &[("Host", "localhost")], "{}").status,
            401,
            "{path}"
        );
    }
    assert!(here.is_string());
}

// ---- A real Ubuntu, in a container: scripts/check-install.sh ----

/// What the other computer says to an app that it lets in. None while it doesn't answer.
fn ask(both: &Both, id: &str, method: &str, path: &str, body: &Value) -> Option<Value> {
    let way = both
        .here
        .try_post(&format!("/servers/{id}/pass"), &json!({}));
    let auth = format!("Bearer {}", way.json()["pass"].as_str()?);
    let headers = [
        ("Authorization", auth.as_str()),
        ("Content-Type", "application/json"),
    ];
    let answer = raw(both.port, method, path, &headers, &body.to_string());
    assert_eq!(answer.status, 200, "{path}: {}", answer.body);
    Some(answer.json())
}

/// Waits for a server that started after this time, and gives the time.
async fn started_after(both: &Both, id: &str, before: i64) -> i64 {
    // A computer that starts takes longer than a program.
    let end = Instant::now() + 4 * PATIENCE;
    loop {
        let about = ask(both, id, "GET", "/about", &json!({}));
        let since = about.and_then(|about| about["upSince"].as_i64());
        if let Some(since) = since.filter(|since| *since > before) {
            return since;
        }
        assert!(Instant::now() < end, "the server does not come back");
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    }
}

#[tokio::test]
#[ignore = "needs a container, which scripts/check-install.sh makes"]
async fn a_server_should_come_and_go_in_a_container() {
    let of = |name: &str| std::env::var(name).expect("scripts/check-install.sh sets it");
    let (tools, container) = (
        PathBuf::from(of("ADE_TEST_TOOLS")),
        of("ADE_TEST_CONTAINER"),
    );
    let both = Both::with(&tools, of("ADE_TEST_PORT").parse().unwrap(), &[]);
    let there = |command: &str| {
        let ssh = std::process::Command::new(tools.join("ssh"))
            .args(["-o", "BatchMode=yes", "hetzner-1", command])
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&ssh.stdout).into_owned();
        assert!(ssh.status.success(), "{command}: {ssh:?}");
        text
    };
    // The words of the real ssh.
    for (host, words) in [
        ("stranger", "compare the fingerprint"),
        ("wrong-key", "ADE can't type a password"),
    ] {
        let looked = both.look(host, None).json();
        let failed = both.ended(looked["id"].as_str().unwrap()).await;
        let problem = failed["problem"].as_str().unwrap_or_default();
        assert!(problem.contains(words), "{failed:#}");
    }

    there("git init --quiet project && mkdir -p .local/share/ade/data");
    let agents = json!({ "fake": { "name": "Pretend", "command": "/usr/local/bin/fake_agent" } });
    let files = "find . -type f -o -type l | sort";
    let before = there(files);
    there(&format!(
        "printf %s '{agents}' >.local/share/ade/data/agents.json"
    ));
    let done = both.install().await;
    assert_eq!(done["state"], "done", "{done:#}");
    assert!(
        done["found"]["system"]
            .as_str()
            .unwrap()
            .starts_with("Ubuntu 24.04")
    );
    let id = done["machine"].as_str().unwrap();
    let task = json!({ "agent": "fake", "folder": "/home/ade/project", "text": "hello" });
    let session = ask(&both, id, "POST", "/sessions", &task).unwrap()["session"]["id"].clone();
    let has_it = || {
        let all = ask(&both, id, "GET", "/sessions", &json!({})).unwrap();
        let mut all = all["sessions"].as_array().unwrap().iter();
        all.any(|one| one["id"] == session)
    };
    let owners = there("ps -eo user:20,args | grep '[a]de-daemon --service'");
    assert!(
        !owners.is_empty() && owners.lines().all(|line| line.starts_with("ade ")),
        "{owners}"
    );

    // A crash, and a computer that starts again without anybody who signs in.
    let first = started_after(&both, id, 0).await;
    there("systemctl --user kill --signal=KILL ade.service");
    let second = started_after(&both, id, first).await;
    let restart = std::process::Command::new("docker")
        .args(["restart", &container])
        .status();
    assert!(restart.unwrap().success());
    let third = started_after(&both, id, second).await;
    assert!(has_it());

    let updated = both
        .run("hetzner-1", Some(id), &json!({ "task": "update" }))
        .await;
    assert_eq!(updated["state"], "done", "{updated:#}");
    started_after(&both, id, third).await;
    assert!(has_it());

    let gone = both
        .run("hetzner-1", Some(id), &json!({ "task": "remove" }))
        .await;
    assert_eq!(gone["state"], "done", "{gone:#}");
    assert_eq!(there(files), before, "something is left");
    assert_eq!(there("pgrep ade-daemon || true"), "");
    assert_eq!(there("ls /var/lib/systemd/linger"), "");
    assert_eq!(count(&both.shared()), 1);
}
