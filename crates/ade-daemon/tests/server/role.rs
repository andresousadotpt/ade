//! A computer that only controls others. `docs/first-run.md` is the contract.

use std::process::Command;

use serde_json::{Value, json};

use crate::shared::{Machine, machine_of};
use crate::support::{Server, TOKEN};

const REFUSED: &str = "This computer only controls other computers";

fn client_of(shared: &Value, id: &str) -> bool {
    machine_of(shared, id)["client"].as_bool().unwrap()
}

#[tokio::test]
async fn a_client_should_run_nothing_and_open_no_other_port() {
    let folder = tempfile::tempdir().unwrap();
    // It was a server before.
    let server = Server::start_with(folder.path(), &["--machine-port", "0"], Some(TOKEN));
    assert!(folder.path().join("terminal.json").exists());
    drop(server);

    let client = Server::start_with(folder.path(), &["--client"], Some(TOKEN));
    assert!(client.ready["machinePort"].is_null());
    assert!(client.ready["phonePort"].is_null());
    assert!(!folder.path().join("terminal.json").exists());
    assert_eq!(client.get("/agents").json()["agents"], json!([]));
    assert!(client.get("/shared").json()["door"].is_null());

    let variable = json!({ "name": "PLACE", "kind": "plain", "value": "here" });
    for (path, body) in [
        (
            "/sessions",
            json!({ "agent": "x", "folder": "/", "text": "go" }),
        ),
        (
            "/variables",
            json!({ "variables": [variable], "replace": false }),
        ),
        ("/variables/found", json!({})),
        ("/images", json!({})),
        ("/runs/1", json!({ "answer": "once" })),
        ("/phones/code", json!({})),
        ("/tools", json!({})),
        ("/tools/sign-in", json!({})),
        // What begins like an allowed one is not allowed.
        ("/shared", json!({})),
        ("/backup", json!({})),
        ("/bench/stop", json!({})),
    ] {
        let answer = client.try_post(path, &body);
        assert_eq!(answer.status, 409, "{path} {}", answer.body);
        assert_eq!(answer.json()["error"], REFUSED);
    }
    // The browser is here, also when the apps are somewhere else.
    assert_eq!(
        client
            .try_post("/tools/await", &json!({ "state": "x" }))
            .status,
        400
    );
    // These don't even exist.
    for path in ["/mcp", "/mcp/x", "/terminal/run"] {
        assert_ne!(client.try_post(path, &json!({})).status, 200, "{path}");
    }
    let no = client.raw("POST", "/sessions", &[("Host", "127.0.0.1")], "{}");
    assert_eq!(no.status, 401, "a stranger hears nothing about the role");

    let mut socket = client.connect().await;
    let open = json!({ "type": "term_open", "termId": 1, "cols": 80, "rows": 24, "mode": "shell" });
    socket.send(open).await;
    assert_eq!(socket.next_of("error").await["message"], REFUSED);
}

#[test]
fn a_client_should_not_start_with_what_only_a_server_has() {
    let folder = tempfile::tempdir().unwrap();
    for flags in [
        &["--machine-port", "0"][..],
        &["--bench"],
        &["--agents", "/dev/null"],
        &["--service", "--machine-port", "0"],
    ] {
        let ended = Command::new(env!("CARGO_BIN_EXE_ade-daemon"))
            .args(["--port", "0", "--client", "--data"])
            .arg(folder.path())
            .args(flags)
            .output()
            .unwrap();
        assert!(!ended.status.success(), "{flags:?}");
        let said = String::from_utf8_lossy(&ended.stderr).into_owned();
        assert!(said.contains("cannot be used with"), "{said}");
    }
}

#[tokio::test]
async fn the_group_should_know_what_a_computer_does_also_after_a_change() {
    let [hetzner, mut mac] = ["hetzner-1", "This Mac"].map(Machine::new);
    mac.start_as_client();
    let (mac_id, hetzner_id) = (mac.id(), hetzner.id());
    assert!(client_of(&mac.shared(), &mac_id));
    mac.join(&hetzner, "This Mac");
    // At once, and not only after the next copy.
    assert!(client_of(&hetzner.shared(), &mac_id));
    assert!(!client_of(&mac.shared(), &hetzner_id));
    // It can use the others, and change what all share.
    let allow = json!({ "machine": mac_id, "allowed": true });
    hetzner.server().post("/shared/control", &allow);
    let pass = format!("/servers/{hetzner_id}/pass");
    assert_eq!(mac.server().try_post(&pass, &json!({})).status, 200);
    mac.set("setting/theme", json!("dark"));
    hetzner.until_it_has("setting/theme", json!("dark")).await;
    // Another one that changes its name doesn't make a server of it.
    let name = json!({ "name": "laptop", "addresses": [] });
    hetzner.set(&format!("machine/{mac_id}"), name);
    // Nobody can reach a client, so it hears of this with its next copy: after 30 seconds, or a change.
    mac.set("setting/theme", json!("light"));
    let renamed = |now: &Value| machine_of(now, &mac_id)["name"] == "laptop";
    let now = mac.until("the new name", renamed).await;
    assert!(client_of(&now, &mac_id));
    assert!(client_of(&hetzner.shared(), &mac_id));

    // The user changes their mind, twice. Its key and its name stay.
    mac.stop();
    mac.port = 0;
    mac.start();
    let is_client = |is: bool| {
        let id = mac_id.clone();
        move |now: &Value| client_of(now, &id) == is
    };
    hetzner.until("a server", is_client(false)).await;
    assert_eq!(mac.id(), mac_id);
    assert_eq!(machine_of(&mac.shared(), &mac_id)["name"], "laptop");
    mac.start_as_client();
    hetzner.until("a client", is_client(true)).await;
}

#[tokio::test]
async fn only_the_computer_itself_should_say_what_it_does() {
    let [mac, hetzner, mini] = Machine::three().await;
    let id = hetzner.id();
    let evil = json!({ "name": "hetzner-1", "addresses": [], "client": true });
    mac.set(&format!("machine/{id}"), evil);
    mac.until_the_others_know().await;
    for machine in [&mac, &hetzner, &mini] {
        assert!(!client_of(&machine.shared(), &id));
    }
}
