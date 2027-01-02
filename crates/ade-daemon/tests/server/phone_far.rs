//! What a phone can do since it is more than a second screen: new sessions, changes, and the other
//! servers of the group. `docs/phone.md` is the contract.

use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::agents::Home;
use crate::changes::repository;
use crate::phones::{Phone, close_code, connect, home_with};
use crate::support::{PATIENCE, Server, lasting_port};

/// Two servers in one group, and a phone of the first one.
pub struct Two {
    _app: tempfile::TempDir,
    pub near: Home,
    pub far: Home,
    pub phone: Phone,
    /// The far one, as the near one calls it.
    pub id: String,
}

pub fn shared(server: &Server) -> Value {
    server.get("/shared").json()
}

pub fn allow(on: &Server, machine: &str, allowed: bool) {
    let body = json!({ "machine": machine, "allowed": allowed });
    on.post("/shared/control", &body);
}

fn name(server: &Server, name: &str) -> String {
    let me = shared(server)["me"].as_str().unwrap().to_owned();
    let address = format!("http://127.0.0.1:{}", server.ready["machinePort"]);
    let content = json!({ "name": name, "addresses": [address] });
    let item = json!({ "item": format!("machine/{me}"), "content": content });
    server.post("/shared/items", &item);
    me
}

impl Two {
    /// The far one lets the app of the near one in, or not.
    pub fn new(allowed: bool, more: &[&str]) -> Self {
        Self::with(allowed, more, &[])
    }

    /// With more flags for each of them.
    pub fn with(allowed: bool, more: &[&str], more_far: &[&str]) -> Self {
        let port = lasting_port().to_string();
        let door = ["--machine-port", "0"];
        let (_app, near) = home_with(&[&door, more].concat());
        let far = Home::with(&[], &[&["--machine-port", &port], more_far].concat());
        let me = name(&near.server, "This Mac");
        let id = name(&far.server, "hetzner-1");
        let made = near.server.post("/shared/invite", &json!({})).json();
        let body = json!({ "invitation": made["invitation"], "name": "hetzner-1" });
        far.server.post("/shared/join", &body);
        allow(&far.server, &me, allowed);
        let phone = connect(&near.server, "phone");
        Self {
            _app,
            near,
            far,
            phone,
            id,
        }
    }

    pub fn at(&self, path: &str) -> String {
        format!("/far/{}{path}", self.id)
    }

    pub fn me(&self) -> String {
        shared(&self.near.server)["me"].as_str().unwrap().to_owned()
    }
}

/// Every answer that a phone got, for what may never be in one.
fn has_no_secret(two: &Two, text: &str) {
    let pass = format!("/servers/{}/pass", two.id);
    let pass = two.near.server.post(&pass, &json!({})).json();
    let port = two.far.server.ready["machinePort"].to_string();
    for secret in [pass["pass"].as_str().unwrap(), &port, &two.far.server.token] {
        assert!(!text.contains(secret), "{text}");
    }
}

#[tokio::test]
async fn a_phone_should_start_a_session_only_in_a_project_that_has_one() {
    let (_app, home) = home_with(&[]);
    let phone = connect(&home.server, "phone");
    let project = home.project();
    let new = |folder: &str| json!({ "agent": "fake", "folder": folder, "text": "hello" });
    let folder = format!("/folder?path={}", project.display());

    // Nothing ran there yet.
    assert_eq!(phone.get("/projects").json(), json!({ "projects": [] }));
    assert_eq!(phone.get(&folder).status, 400);
    let text = project.to_str().unwrap();
    assert_eq!(phone.post("/sessions", &new(text)).status, 400);

    home.start("hello").await.done().await;
    let known = json!({ "projects": [{ "path": text, "name": "project" }] });
    assert_eq!(phone.get("/projects").json(), known);
    assert_eq!(phone.get(&folder).body, home.server.get(&folder).body);
    let options = "/agents/fake/options";
    assert_eq!(phone.get(options).body, home.server.get(options).body);
    std::fs::create_dir(project.join("inside")).unwrap();
    let parent = home.folder.path().to_str().unwrap();
    for other in [
        "/",
        "",
        "project",
        parent,
        &format!("{text}/inside"),
        &format!("{text}/"),
        &format!("{text}/."),
        &format!("{text}/../project"),
    ] {
        let answer = phone.post("/sessions", &new(other));
        assert_eq!(answer.status, 400, "{other}");
        assert!(answer.body.contains("only in a project"), "{}", answer.body);
        assert_eq!(phone.get(&format!("/folder?path={other}")).status, 400);
    }

    let started = phone.post("/sessions", &new(text)).json();
    let id = started["session"]["id"].as_str().unwrap();
    home.watch(id).await.done().await;
    assert_eq!(started["session"]["worktree"], false, "there is no Git");

    let stranger = Phone {
        cookie: String::new(),
        ..phone.clone()
    };
    for path in [
        "/projects",
        &folder,
        options,
        "/shared",
        "/push",
        &format!("/sessions/{id}/changes"),
    ] {
        assert_eq!(stranger.get(path).status, 401, "{path}");
    }
    for path in ["/sessions", "/push", "/push/off"] {
        assert_eq!(stranger.post(path, &new(text)).status, 401, "{path}");
    }
}

#[tokio::test]
async fn a_phone_should_always_get_a_separate_copy_with_git() {
    let (_app, home) = home_with(&[]);
    let phone = connect(&home.server, "phone");
    let project = repository(&home);
    home.start("hello").await.done().await;
    for asked in [json!(false), Value::Null] {
        let mut body = json!({ "agent": "fake", "folder": project, "text": "write b.txt" });
        if !asked.is_null() {
            body["worktree"] = asked;
        }
        let session = phone.post("/sessions", &body).json()["session"].clone();
        assert_eq!(session["worktree"], true, "{session}");
        let id = session["id"].as_str().unwrap();
        home.watch(id).await.done().await;
        assert!(!project.join("b.txt").exists());
        let path = format!("/sessions/{id}/changes");
        let changes = phone.get(&path);
        assert_eq!(changes.body, home.server.get(&path).body);
        assert_eq!(changes.json()["files"][0]["path"], "b.txt");
    }
    // The copies belong to the same project.
    let projects = phone.get("/projects").json();
    assert_eq!(projects["projects"].as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn a_phone_should_use_another_server_through_its_own() {
    let two = Two::new(true, &[]);
    let (phone, far) = (&two.phone, &two.far);
    let mut seen = phone.get("/shared").body;
    let all = phone.get("/shared").json();
    assert_eq!(all["me"], two.me());
    let machines = all["machines"].as_array().unwrap();
    let names: Vec<_> = machines.iter().map(|one| &one["name"]).collect();
    assert_eq!(names, ["This Mac", "hetzner-1"]);

    let open = phone.get(&format!("/far/{}", two.id));
    assert_eq!((open.status, &*open.body), (200, r#"{"ok":true}"#));
    repository(far);
    let mut first = far.start("write b.txt").await;
    first.done().await;
    for path in [
        "/agents".to_owned(),
        "/sessions".to_owned(),
        "/projects".to_owned(),
        "/agents/fake/options".to_owned(),
        format!("/folder?path={}", far.project().display()),
        format!("/sessions/{}/rows?limit=50", first.id),
        format!("/sessions/{}/turns", first.id),
        format!("/sessions/{}/changes", first.id),
        format!("/sessions/{}/find?q=b", first.id),
    ] {
        let given = phone.get(&two.at(&path));
        assert_eq!(given.status, 200, "{path}: {}", given.body);
        assert!(given.head.contains("cache-control: no-store"), "{path}");
        let wanted = far.server.get(&path).json();
        if !path.ends_with("changes") {
            assert_eq!(given.json(), wanted, "{path}");
        }
        seen.push_str(&given.body);
    }
    // The near one has nothing of it.
    let sessions = phone.get("/sessions").json()["sessions"].clone();
    assert_eq!(sessions, json!([]));

    // Start one there, follow it, and answer.
    let body =
        json!({ "agent": "fake", "folder": far.project(), "text": "ask", "worktree": false });
    let started = phone.post(&two.at("/sessions"), &body);
    assert_eq!(started.status, 200, "{}", started.body);
    seen.push_str(&started.body);
    let started = started.json()["session"].clone();
    assert_eq!(started["worktree"], true);
    let id = started["id"].as_str().unwrap();
    let mut socket = phone.socket_at(&two.at("/ws")).await;
    socket.subscribe(id, 0).await;
    let mut ask = None;
    while ask.is_none() {
        let message = socket.next_of("events").await;
        seen.push_str(&message.to_string());
        let events = message["events"].as_array().unwrap();
        ask = events.iter().find(|event| event["kind"] == "ask").cloned();
    }
    let ask = ask.unwrap();
    socket
        .send(json!({
            "type": "answer", "sessionId": id, "rowId": ask["rowId"],
            "optionId": ask["options"][0]["id"],
        }))
        .await;
    far.watch(id).await.done().await;
    let path = two.at(&format!("/sessions/{id}/settle"));
    let settled = phone.post(&path, &json!({ "settled": true }));
    assert_eq!(settled.json()["session"]["settled"], true);
    assert_eq!(phone.post(&path, &json!({ "settled": 1 })).status, 400);
    seen.push_str(&settled.body);
    has_no_secret(&two, &seen);

    // Its picture comes as a picture, and nothing else can.
    let image = "/images/made-up";
    assert_eq!(phone.get(&two.at(image)).status, 404);
}

#[tokio::test]
async fn nothing_else_should_go_through_to_another_server() {
    let two = Two::new(true, &[]);
    let phone = &two.phone;
    two.far.start("hello").await.done().await;
    let stranger = Phone {
        cookie: String::new(),
        ..phone.clone()
    };
    for path in [
        "/variables",
        "/shared",
        "/phones",
        "/me",
        "/push",
        "/about",
        "/computer",
        "/runs",
        "/terminals",
        "/backup",
        "/health",
        "/machine/pass",
        "/sessions/../variables",
        "/sessions/%2e%2e/variables",
        "/folder",
        "/folder?path=/",
        "/folder?path=/&path=/",
    ] {
        let status = phone.get(&two.at(path)).status;
        assert!(matches!(status, 400 | 404), "{path}: {status}");
        assert_eq!(stranger.get(&two.at(path)).status, 401, "{path}");
    }
    let session = json!({ "agent": "fake", "folder": "/", "text": "x" });
    for path in [
        "/sessions",
        "/variables",
        "/shared/control",
        "/shared/remove",
        "/phones/code",
        "/pair",
        "/leave",
        "/push",
        "/agents",
    ] {
        let status = phone.post(&two.at(path), &session).status;
        assert!(matches!(status, 400 | 404), "{path}: {status}");
        assert_eq!(stranger.post(&two.at(path), &session).status, 401);
    }
    assert!(stranger.open_at(&two.at("/ws")).await.is_none());
    let made_up = format!("/far/{}", "0".repeat(64));
    assert_eq!(phone.get(&made_up).status, 404);
    assert_eq!(phone.get(&format!("{made_up}/sessions")).status, 404);
    assert!(phone.open_at(&format!("{made_up}/ws")).await.is_none());
    assert_eq!(
        phone.get(&format!("/far/{}/sessions", two.me())).status,
        404
    );

    let mut socket = phone.socket_at(&two.at("/ws")).await;
    for refused in [
        json!({ "type": "term_open", "termId": 1, "cols": 80, "rows": 24, "mode": "shell" }),
        json!({ "type": "sign_in_start", "agent": "fake", "methodId": "x" }),
        json!({ "type": "set_option", "sessionId": "s1", "optionId": "model", "value": "x" }),
        json!({ "type": "nothing" }),
    ] {
        socket.send(refused.clone()).await;
        assert_eq!(socket.next().await.unwrap()["type"], "error", "{refused}");
    }
    // What the app there hears of, and a phone does not.
    let mut app = two.far.server.connect().await;
    let port = json!({ "name": "PORT", "kind": "plain", "value": "4000", "project": null, "environment": null });
    let body = json!({ "variables": [port], "replace": false });
    two.far.server.post("/variables", &body);
    app.next_of("variables").await;
    let _chat = two.far.start("hello").await;
    loop {
        let message = socket.next().await.unwrap();
        assert!(!["variables", "shared", "runs"].contains(&message["type"].as_str().unwrap()));
        if message["type"] == "session" {
            break;
        }
    }
}

#[tokio::test]
async fn a_server_that_lets_nobody_in_should_say_so() {
    let two = Two::new(false, &[]);
    let phone = &two.phone;
    for path in ["", "/sessions"] {
        assert_eq!(phone.get(&two.at(path)).status, 403, "{path}");
    }
    let mut socket = phone.open_at(&two.at("/ws")).await.unwrap();
    socket.send(json!({ "type": "hello" })).await;
    assert_eq!(close_code(&mut socket).await, Some(4401));

    // Later it does, and then it does not any more.
    allow(&two.far.server, &two.me(), true);
    let again = format!("{}?again=true", two.at(""));
    assert_eq!(phone.get(&again).status, 200);
    let mut socket = phone.socket_at(&two.at("/ws")).await;
    assert_eq!(phone.get(&two.at("/sessions")).status, 200);
    allow(&two.far.server, &two.me(), false);
    assert_eq!(close_code(&mut socket).await, Some(4401));
    assert_eq!(phone.get(&two.at("/sessions")).status, 403);
}

#[tokio::test]
async fn removing_a_phone_should_also_close_its_way_to_others() {
    let two = Two::new(true, &[]);
    let mut socket = two.phone.socket_at(&two.at("/ws")).await;
    let listed = two.near.server.get("/phones").json();
    let id = listed["phones"][0]["id"].as_str().unwrap().to_owned();
    two.near
        .server
        .post(&format!("/phones/{id}/remove"), &json!({}));
    assert_eq!(close_code(&mut socket).await, Some(4401));
    assert_eq!(two.phone.get(&two.at("/sessions")).status, 401);
}

#[tokio::test]
async fn a_server_that_is_off_should_come_back_with_a_new_pass() {
    let mut two = Two::new(true, &[]);
    assert_eq!(two.phone.get(&two.at("/sessions")).status, 200);
    let mut socket = two.phone.socket_at(&two.at("/ws")).await;
    let port = two.far.server.ready["machinePort"].to_string();
    let _ = two.far.server.child.kill();
    let _ = two.far.server.child.wait();
    assert_eq!(close_code(&mut socket).await, Some(1013));
    assert_eq!(two.phone.get(&two.at("/sessions")).status, 502);
    two.far.restart_with(&["--machine-port", &port]);
    // The old pass is over, and the near one gets another one by itself.
    let ends = Instant::now() + PATIENCE;
    while two.phone.get(&two.at("/sessions")).status != 200 {
        assert!(Instant::now() < ends, "it does not come back");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    two.phone.socket_at(&two.at("/ws")).await;
}
