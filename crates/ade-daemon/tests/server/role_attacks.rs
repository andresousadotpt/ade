//! Attacks on a computer that only controls others, by the one who reviewed it.

use std::time::Duration;

use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use serde_json::{Value, json};

use crate::agents::Home;
use crate::shared::{Machine, machine_of};
use crate::support::{PATIENCE, Server, TOKEN, seed};

const REFUSED: &str = "This computer only controls other computers";

fn rows(server: &Server, id: &str) -> String {
    server.get(&format!("/sessions/{id}/rows")).body
}

/// A message goes into the saved chat of an old session, although nobody can answer it here.
#[tokio::test]
async fn a_client_should_not_write_into_old_sessions() {
    let folder = tempfile::tempdir().unwrap();
    seed(folder.path(), 1, 5);
    let client = Server::start_with(folder.path(), &["--client"], Some(TOKEN));
    let sessions = client.get("/sessions").json();
    let id = sessions["sessions"][0]["id"].as_str().unwrap().to_owned();
    let before = client.last_seq(&id);
    let mut socket = client.connect().await;
    socket
        .send(json!({ "type": "prompt", "sessionId": id, "text": "made-up message" }))
        .await;
    let said = tokio::time::timeout(Duration::from_secs(2), socket.next_of("error")).await;
    assert_eq!(client.last_seq(&id), before, "{}", rows(&client, &id));
    assert_eq!(said.expect("an answer")["message"], REFUSED);
}

/// The same with a session of a real process.
#[tokio::test]
async fn a_client_should_leave_a_live_session_as_it_is() {
    let mut home = Home::new(&[]);
    let id = home.start("hello").await.id;
    tokio::time::sleep(Duration::from_millis(1_000)).await;
    home.server.signal("-TERM");
    home.server.child.wait().unwrap();
    home.server = Server::start_with(home.folder.path(), &["--client"], None);
    let before = home.server.last_seq(&id);
    let mut socket = home.server.connect().await;
    socket
        .send(json!({ "type": "prompt", "sessionId": id, "text": "made-up message" }))
        .await;
    let said = tokio::time::timeout(Duration::from_secs(2), socket.next_of("error")).await;
    assert!(said.is_ok(), "no answer");
    assert_eq!(home.server.last_seq(&id), before);
    for message in [
        json!({ "type": "retry", "sessionId": id }),
        json!({ "type": "set_option", "sessionId": id, "optionId": "model", "value": "x" }),
        json!({ "type": "sign_in_open", "agent": "fake" }),
    ] {
        socket.send(message.clone()).await;
        let said = tokio::time::timeout(PATIENCE, socket.next_of("error")).await;
        assert!(said.is_ok(), "{message}");
    }
    assert_eq!(home.server.last_seq(&id), before);
}

/// "A client gets no variables": the helper takes one that a member sealed for it, and keeps it.
#[tokio::test]
async fn a_client_should_get_no_variables() {
    let [hetzner, mut mac] = ["hetzner-1", "This Mac"].map(Machine::new);
    mac.start_as_client();
    let id = mac.id();
    mac.join(&hetzner, "This Mac");
    let allow = json!({ "machine": hetzner.id(), "allowed": true });
    mac.server().post("/shared/control", &allow);
    let has_key = |now: &Value| machine_of(now, &id)["recipient"].is_string();
    let now = hetzner.until("its key", has_key).await;
    let key: age::pq::Recipient = machine_of(&now, &id)["recipient"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap();
    let label = json!({ "id": "00112233445566aa", "name": "DATABASE_URL", "kind": "secret", "project": null, "environment": "development" });
    let sealed =
        BASE64_STANDARD.encode(age::encrypt(&key, format!("{label}\nmade-up").as_bytes()).unwrap());
    let body = json!({ "boxes": [{ "id": label["id"], "machine": id, "sealed": sealed }] });
    let answer = hetzner.server().try_post("/shared/variables", &body);
    if answer.status != 200 {
        return; // refused at once is fine, too
    }
    // It has no address, so it has to ask. It does that after a change of its own.
    mac.set("setting/theme", json!("dark"));
    let end = std::time::Instant::now() + PATIENCE / 4;
    while std::time::Instant::now() < end {
        let has = mac.server().get("/variables").json();
        assert_eq!(has["variables"], json!([]), "the client has it");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// Everything but the routes of the contract, with other ways to write a path.
#[tokio::test]
async fn a_client_should_refuse_other_ways_to_write_a_path() {
    let folder = tempfile::tempdir().unwrap();
    let client = Server::start_with(folder.path(), &["--client"], Some(TOKEN));
    for path in [
        "/shared/../sessions",
        "/shared/%2e%2e/sessions",
        "//sessions",
        "/shared//sessions",
        "/servers/x/../../variables",
        "/installs/../sessions",
        "/SHARED/../sessions",
        "http://127.0.0.1/sessions",
        "/sessions?/shared/",
        "/terminal/run",
        "/terminal/hello",
        "/terminal/secret",
        "/mcp",
        "/bench/load",
    ] {
        let answer = client.try_post(path, &json!({ "agent": "x", "folder": "/", "text": "go" }));
        assert!(
            [400, 404, 405, 409].contains(&answer.status),
            "{path} {}",
            answer.status
        );
        assert!(
            answer.status == 409 || answer.body.is_empty(),
            "{path} {}",
            answer.body
        );
    }
    for method in ["PUT", "PATCH", "DELETE", "TRACE", "get"] {
        let auth = format!("Bearer {TOKEN}");
        let headers = [("Host", "127.0.0.1"), ("Authorization", auth.as_str())];
        let answer = client.raw(method, "/sessions", &headers, "{}");
        assert!(
            [405, 409, 400].contains(&answer.status),
            "{method} {}",
            answer.status
        );
    }
    // Only its own port.
    let pid = client.child.id().to_string();
    let listening = std::process::Command::new("ss").args(["-Hltnp"]).output();
    if let Ok(listening) = listening {
        let all = String::from_utf8_lossy(&listening.stdout).into_owned();
        let own: Vec<_> = all
            .lines()
            .filter(|l| l.contains(&format!("pid={pid},")))
            .collect();
        assert!(
            own.len() == 1 && own[0].contains(&format!("127.0.0.1:{}", client.port)),
            "{own:?}"
        );
    }
}
