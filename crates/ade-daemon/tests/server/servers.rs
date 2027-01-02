//! Apps that use the server of another machine. `docs/servers.md` is the contract.

use serde_json::{Value, json};
use tokio_tungstenite::tungstenite::Message;

use crate::shared::{Machine, NONCE, Pretend, machine_of};
use crate::support::{Answer, Server, Socket, TOKEN, raw};

const ORIGIN: &str = "app://ade";

/// Two that share their settings. The app of the first one may use the second one.
pub async fn two() -> [Machine; 2] {
    let all = ["This Mac", "hetzner-1"].map(Machine::new);
    let body = json!({ "invitation": all[0].invite(), "name": "hetzner-1", "control": true });
    all[1].server().post("/shared/join", &body);
    all
}

/// A request to get a pass for the app of `from`.
fn ask(from: &Machine, to: &str) -> Answer {
    let path = format!("/servers/{to}/pass");
    from.server().try_post(&path, &json!({}))
}

pub fn pass(from: &Machine, to: &Machine) -> String {
    let answer = ask(from, &to.id());
    assert_eq!(answer.status, 200, "{}", answer.body);
    answer.json()["pass"].as_str().unwrap().to_owned()
}

pub fn allow(on: &Machine, machine: &str, allowed: bool) {
    let body = json!({ "machine": machine, "allowed": allowed });
    on.server().post("/shared/control", &body);
}

/// Like the app, with a pass.
fn far(port: u16, method: &str, path: &str, pass: &str, body: &str) -> Answer {
    let pass = format!("Bearer {pass}");
    let headers = [
        ("Host", "hetzner-1:41830"),
        ("Origin", ORIGIN),
        ("Content-Type", "application/json"),
        ("Authorization", pass.as_str()),
    ];
    raw(port, method, path, &headers, body)
}

async fn say_hello(port: u16, token: &str) -> Socket {
    let mut socket = Socket::open(port, Some(ORIGIN)).await.unwrap();
    socket
        .send(json!({ "type": "hello", "token": token }))
        .await;
    socket
}

/// Reads until the connection closes, and says why.
async fn code_of(socket: &mut Socket) -> u16 {
    loop {
        match socket.message().await {
            Some(Message::Close(Some(frame))) => return frame.code.into(),
            Some(_) => {}
            None => return 0,
        }
    }
}

#[tokio::test]
async fn an_app_should_use_another_server_like_its_own() {
    let [mac, hetzner] = two().await;
    let control =
        |on: &Machine, of: &Machine| machine_of(&on.shared(), &of.id())["control"].clone();
    assert_eq!(control(&hetzner, &mac), true);
    // Only in this direction.
    assert_eq!(control(&mac, &hetzner), false);
    assert_eq!(ask(&hetzner, &mac.id()).status, 403);

    let pass = pass(&mac, &hetzner);
    let about = far(hetzner.port, "GET", "/about", &pass, "");
    assert!(
        about
            .head
            .contains("access-control-allow-origin: app://ade")
    );
    let about = about.json();
    assert!(about["memory"]["total"].as_u64().unwrap() > 0, "{about}");
    assert_eq!(about["version"], env!("CARGO_PKG_VERSION"));
    let mut socket = say_hello(hetzner.port, &pass).await;
    assert_eq!(socket.next().await.unwrap()["type"], "ready");
    // What the app does there is on that server, and not on its own.
    let variable = json!({ "name": "PLACE", "kind": "plain", "value": "there" });
    let variable = json!({ "variables": [variable], "replace": false });
    let answer = far(
        hetzner.port,
        "POST",
        "/variables",
        &pass,
        &variable.to_string(),
    );
    assert_eq!(answer.status, 200, "{}", answer.body);
    assert!(hetzner.server().get("/variables").body.contains("PLACE"));
    assert!(!mac.server().get("/variables").body.contains("PLACE"));
    // A pass is not something that stays: nothing on the disk knows it.
    assert!(!crate::support::folder_contains(
        hetzner.folder.path(),
        &pass
    ));
    assert!(!crate::support::folder_contains(mac.folder.path(), &pass));
}

#[tokio::test]
async fn a_pass_and_a_token_should_only_count_on_their_own_port() {
    let [mac, hetzner] = two().await;
    let pass = pass(&mac, &hetzner);
    let door = hetzner.port;
    let app = hetzner.server().port;
    assert_eq!(far(door, "GET", "/sessions", &pass, "").status, 200);
    for wrong in ["", "x", TOKEN, &pass[1..], &pass.to_uppercase()] {
        assert_eq!(far(door, "GET", "/sessions", wrong, "").status, 401);
    }
    let auth = format!("Bearer {pass}");
    let local = [("Host", "127.0.0.1"), ("Authorization", auth.as_str())];
    assert_eq!(raw(app, "GET", "/sessions", &local, "").status, 401);
    let mut socket = say_hello(app, &pass).await;
    assert_eq!(code_of(&mut socket).await, 1008);
    for wrong in ["", TOKEN] {
        let mut socket = say_hello(door, wrong).await;
        assert_eq!(code_of(&mut socket).await, 1008);
    }
    // It is for one server.
    assert_eq!(far(mac.port, "GET", "/sessions", &pass, "").status, 401);
    // Not from a web page, also with the pass.
    for origin in ["https://example.com", "null", "http://127.0.0.1"] {
        let headers = [("Origin", origin), ("Authorization", auth.as_str())];
        let answer = raw(door, "GET", "/sessions", &headers, "");
        assert_eq!(answer.status, 403);
        assert!(!answer.head.contains("access-control"));
        assert!(Socket::open(door, Some(origin)).await.is_err());
    }
    // What is only for programs on that computer is not here.
    for path in [
        "/mcp",
        "/mcp/x",
        "/tools/await",
        "/tools/signed-in",
        "/terminal/run",
        "/terminal/program",
        "/diff/bench",
        "/bench/load",
    ] {
        for method in ["GET", "POST"] {
            let answer = far(door, method, path, &pass, "{}");
            assert_eq!(answer.status, 404, "{method} {path}");
        }
    }
}

#[tokio::test]
async fn only_a_machine_that_the_user_allowed_should_get_a_pass() {
    let [mac, hetzner] = two().await;
    let id = mac.id();
    allow(&hetzner, &id, false);
    let refused = ask(&mac, &hetzner.id());
    assert_eq!(refused.status, 403);
    assert!(
        refused.body.contains("does not let the app"),
        "{}",
        refused.body
    );
    // Nobody can say yes to a machine that is not there, and a server needs no pass for itself.
    for machine in ["0".repeat(64), hetzner.id()] {
        let body = json!({ "machine": machine, "allowed": true });
        let answer = hetzner.server().try_post("/shared/control", &body);
        assert_eq!(answer.status, 400);
        assert_eq!(ask(&hetzner, &machine).status, 404);
    }

    // By hand, with everything that can be wrong.
    let mut pretend = Pretend::new(7, &hetzner);
    let body = |challenge: &str, to: &str| {
        json!({ "to": to, "challenge": challenge, "nonce": NONCE }).to_string()
    };
    let try_ask = |pretend: &Pretend| {
        let challenge = pretend.challenge();
        let answer = pretend.send("/machine/pass", &body(&challenge, &pretend.other), &[]);
        (challenge, answer)
    };
    assert_eq!(try_ask(&pretend).1.status, 403);
    pretend.join(&hetzner.invite());
    let (_, answer) = try_ask(&pretend);
    assert_eq!(pretend.read(&answer)["pass"], Value::Null);
    allow(&hetzner, &pretend.id, true);
    let (challenge, answer) = try_ask(&pretend);
    let pass = pretend.read(&answer)["pass"].clone();
    let pass = pass.as_str().unwrap();
    assert_eq!(far(hetzner.port, "GET", "/shared", pass, "").status, 200);
    // The same request once more, one for another machine, and one with a wrong signature.
    let again = pretend.send("/machine/pass", &body(&challenge, &pretend.other), &[]);
    assert_eq!(again.status, 401);
    let elsewhere = body(&pretend.challenge(), &id);
    assert_eq!(pretend.send("/machine/pass", &elsewhere, &[]).status, 401);
    let right = body(&pretend.challenge(), &pretend.other);
    let thief = [("ade-machine", id.as_str())];
    assert_eq!(pretend.send("/machine/pass", &right, &thief).status, 403);

    // A server that is off.
    let mut hetzner = hetzner;
    let there = hetzner.id();
    hetzner.stop();
    assert_eq!(ask(&mac, &there).status, 502);
    // After a restart the user does not have to say it again, and old passes are gone.
    hetzner.start();
    assert_eq!(far(hetzner.port, "GET", "/shared", pass, "").status, 401);
    let (_, answer) = try_ask(&pretend);
    assert!(pretend.read(&answer)["pass"].is_string());
}

#[tokio::test]
async fn a_no_should_end_what_is_open() {
    let [mac, hetzner] = two().await;
    let id = mac.id();
    let removals: [&dyn Fn(); 3] = [
        &|| allow(&hetzner, &id, false),
        &|| {
            drop(
                hetzner
                    .server()
                    .post("/shared/remove", &json!({ "machine": id })),
            )
        },
        &|| drop(hetzner.server().post("/shared/leave", &json!({}))),
    ];
    for remove in removals.iter().take(2) {
        allow(&hetzner, &id, true);
        let pass = pass(&mac, &hetzner);
        let mut socket = say_hello(hetzner.port, &pass).await;
        assert_eq!(socket.next().await.unwrap()["type"], "ready");
        remove();
        assert_eq!(code_of(&mut socket).await, 4401);
        assert_eq!(far(hetzner.port, "GET", "/shared", &pass, "").status, 401);
        let mut socket = say_hello(hetzner.port, &pass).await;
        assert_eq!(code_of(&mut socket).await, 1008);
    }
    // Leaving ends it, too. And it needs another yes in the next group.
    let other = Machine::new("mac-mini");
    other.join(&hetzner, "mac-mini");
    let id = other.id();
    allow(&hetzner, &id, true);
    let pass = pass(&other, &hetzner);
    let mut socket = say_hello(hetzner.port, &pass).await;
    assert_eq!(socket.next().await.unwrap()["type"], "ready");
    removals[2]();
    assert_eq!(code_of(&mut socket).await, 4401);
    hetzner.join(&other, "hetzner-1");
    assert_eq!(machine_of(&hetzner.shared(), &id)["control"], false);
    assert_eq!(ask(&other, &hetzner.id()).status, 403);
}

#[tokio::test]
async fn strangers_should_not_hold_the_door_closed() {
    let [mac, hetzner] = two().await;
    let pass = pass(&mac, &hetzner);
    // Each of these says nothing.
    let mut silent = Vec::new();
    for _ in 0..100 {
        silent.push(Socket::open(hetzner.port, Some(ORIGIN)).await);
    }
    let mut socket = say_hello(hetzner.port, &pass).await;
    assert_eq!(socket.next().await.unwrap()["type"], "ready");
    assert_eq!(far(hetzner.port, "GET", "/about", &pass, "").status, 200);
    // The one that is known stays, and gets a sign of life.
    while !matches!(socket.message().await.unwrap(), Message::Ping(_)) {}
}

#[tokio::test]
async fn a_server_should_start_when_its_door_is_taken() {
    let other = Machine::new("This Mac");
    let folder = tempfile::tempdir().unwrap();
    let port = other.port.to_string();
    let server = Server::start_with(folder.path(), &["--machine-port", &port], Some(TOKEN));
    assert!(server.ready.get("machinePort").is_none());
    assert_eq!(server.get("/shared").json()["door"], Value::Null);
}
