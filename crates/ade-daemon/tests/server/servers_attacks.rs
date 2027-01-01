//! Attacks on servers that let apps of other machines in. Each one says what the contract promises.

use std::io::{ErrorKind, Read, Write};
use std::net::TcpStream;
use std::path::Path;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tokio_tungstenite::tungstenite::Message;

use crate::shared::{Machine, NONCE, Pretend, machine_of, print_of, signed};
use crate::support::{PATIENCE, Socket, assert_ends, command_of, raw, raw_unless_cut};

/// A machine whose app may use the server.
fn let_in(server: &Machine, number: u8) -> Pretend {
    let mut pretend = Pretend::new(number, server);
    pretend.join(&server.invite());
    allow(server, &pretend.id, true);
    pretend
}

fn allow(on: &Machine, machine: &str, allowed: bool) {
    let body = json!({ "machine": machine, "allowed": allowed });
    on.server().post("/shared/control", &body);
}

fn body(pretend: &Pretend) -> String {
    json!({ "to": pretend.other, "challenge": pretend.challenge(), "nonce": NONCE }).to_string()
}

fn pass(pretend: &Pretend) -> Value {
    let answer = pretend.send("/machine/pass", &body(pretend), &[]);
    pretend.read(&answer)["pass"].clone()
}

fn get(port: u16, path: &str, pass: &str) -> u16 {
    let auth = format!("Bearer {pass}");
    raw(port, "GET", path, &[("Authorization", &auth)], "").status
}

/// The head of a request to add a variable. The server has read it, and waits for the body, which this
/// gives back.
fn begin(port: u16, pass: &str, name: &str) -> (TcpStream, String) {
    let variable = json!({ "name": name, "kind": "plain", "value": "x" });
    let body = json!({ "variables": [variable], "replace": false }).to_string();
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    let length = body.len();
    write!(
        stream,
        "POST /variables HTTP/1.1\r\nHost: x\r\nAuthorization: Bearer {pass}\r\n\
         Content-Type: application/json\r\nContent-Length: {length}\r\nExpect: 100-continue\r\n\r\n"
    )
    .unwrap();
    let mut answer = [0; 25];
    stream.read_exact(&mut answer).unwrap();
    assert_eq!(&answer, b"HTTP/1.1 100 Continue\r\n\r\n");
    (stream, body)
}

fn is_closed(stream: &mut TcpStream) -> bool {
    stream.set_read_timeout(Some(PATIENCE)).unwrap();
    match stream.read(&mut [0; 512]) {
        Ok(read) => read == 0,
        Err(error) => !matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut),
    }
}

/// "A machine that is removed from the group loses this at once, and its open connections end."
#[tokio::test]
async fn a_request_that_began_before_the_no_should_do_nothing_after_it() {
    let server = Machine::new("hetzner-1");
    for (name, remove) in [("SWITCH", false), ("REMOVED", true)] {
        let pretend = let_in(&server, if remove { 8 } else { 7 });
        let pass = pass(&pretend);
        let pass = pass.as_str().unwrap();
        let (mut stream, rest) = begin(server.port, pass, name);
        if remove {
            let body = json!({ "machine": pretend.id });
            server.server().post("/shared/remove", &body);
        } else {
            allow(&server, &pretend.id, false);
        }
        assert_eq!(get(server.port, "/about", pass), 401);
        let _ = stream.write_all(rest.as_bytes());
        assert!(is_closed(&mut stream), "{name}");
        let saved = server.server().get("/variables").body.contains(name);
        assert!(!saved, "{name} was saved after the no");
    }
}

/// The same promise: nothing of it stays open, also when nothing is asked.
#[tokio::test]
async fn an_http_connection_should_end_with_the_no() {
    let server = Machine::new("hetzner-1");
    let pretend = let_in(&server, 7);
    let pass = pass(&pretend);
    let mut stream = TcpStream::connect(("127.0.0.1", server.port)).unwrap();
    let pass = pass.as_str().unwrap();
    write!(stream, "GET /health HTTP/1.1\r\nHost: x\r\n\r\nGET /about HTTP/1.1\r\nHost: x\r\nAuthorization: Bearer {pass}\r\n\r\n").unwrap();
    let mut seen = Vec::new();
    let mut part = [0; 4096];
    while !String::from_utf8_lossy(&seen).contains("tookMs") {
        let read = stream.read(&mut part).unwrap();
        seen.extend_from_slice(&part[..read]);
    }
    allow(&server, &pretend.id, false);
    assert!(is_closed(&mut stream));
}

/// The user turned it off, and saw it turned off.
#[tokio::test]
async fn a_no_should_count_after_a_restart_also_when_the_first_try_failed() {
    let mut server = Machine::new("hetzner-1");
    let pretend = let_in(&server, 7);
    assert!(pass(&pretend).is_string());
    let file = server.folder.path().join("ade.sqlite3");
    {
        // In the place of a full disk.
        let other = rusqlite::Connection::open(&file).unwrap();
        other.execute_batch("BEGIN IMMEDIATE").unwrap();
        let no = json!({ "machine": pretend.id, "allowed": false });
        let first = server.server().try_post("/shared/control", &no);
        assert_eq!(first.status, 500, "{}", first.body);
        assert!(first.body.contains("It is off now"), "{}", first.body);
        // After this, the server reads everything from the database again.
        let setting = json!({ "item": "setting/news", "content": "x" });
        let other_work = server.server().try_post("/shared/items", &setting);
        assert_eq!(other_work.status, 500, "{}", other_work.body);
        assert_eq!(pass(&pretend), Value::Null, "the database has the old yes");
        other.execute_batch("ROLLBACK").unwrap();
    }
    assert_eq!(machine_of(&server.shared(), &pretend.id)["control"], false);
    until_saved(&file, &pretend.id).await;
    server.stop();
    server.start();
    assert_eq!(pass(&pretend), Value::Null, "it is let in again");
}

/// Nobody has to try again for it.
async fn until_saved(file: &Path, machine: &str) {
    let saved = rusqlite::Connection::open(file).unwrap();
    let ends = Instant::now() + PATIENCE;
    let sql = "SELECT control FROM shared_machines WHERE id = ?1";
    while saved.query_row(sql, [machine], |row| row.get(0)).unwrap() {
        assert!(Instant::now() < ends, "the no was never saved");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// Its own connection closes before it gets an answer.
#[tokio::test]
async fn an_app_that_turns_itself_off_should_stay_off_after_a_restart() {
    let mut server = Machine::new("hetzner-1");
    let pretend = let_in(&server, 7);
    let key = pass(&pretend).as_str().unwrap().to_owned();
    let no = json!({ "machine": pretend.id, "allowed": false }).to_string();
    let auth = format!("Bearer {key}");
    let mut stream = TcpStream::connect(("127.0.0.1", server.port)).unwrap();
    write!(
        stream,
        "POST /shared/control HTTP/1.1\r\nHost: x\r\nAuthorization: {auth}\r\n\
         Content-Type: application/json\r\nContent-Length: {}\r\n\r\n{no}",
        no.len()
    )
    .unwrap();
    until_saved(&server.folder.path().join("ade.sqlite3"), &pretend.id).await;
    server.stop();
    server.start();
    assert_eq!(pass(&pretend), Value::Null);
}

/// It would stay in there after this server turned it away.
#[tokio::test]
async fn an_app_from_another_machine_should_get_no_pass_for_a_third_one() {
    let [first, second] = ["hetzner-1", "mac-mini"].map(Machine::new);
    second.join(&first, "mac-mini");
    let pretend = let_in(&first, 7);
    allow(&second, &first.id(), true);
    let path = format!("/servers/{}/pass", second.id());
    // For the app on that computer.
    let own = first.server().post(&path, &json!({}));
    assert!(own.json()["pass"].is_string());
    let auth = format!("Bearer {}", pass(&pretend).as_str().unwrap());
    let headers = [("Authorization", auth.as_str())];
    assert_eq!(raw(first.port, "GET", "/about", &headers, "").status, 200);
    assert_eq!(raw(first.port, "POST", &path, &headers, "{}").status, 404);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn nothing_should_slip_through_while_the_switch_is_turned_off() {
    let server = Machine::new("hetzner-1");
    let pretend = let_in(&server, 7);
    for round in 0..10 {
        allow(&server, &pretend.id, true);
        let key = pass(&pretend).as_str().unwrap().to_owned();
        let port = server.port;
        let opening = [(); 6].map(|()| {
            let key = key.clone();
            tokio::spawn(async move {
                let mut socket = Socket::open(port, None).await.unwrap();
                socket.send(json!({ "type": "hello", "token": key })).await;
                socket
            })
        });
        let new = std::thread::scope(|scope| {
            let asking = scope.spawn(|| [(); 3].map(|()| pass(&pretend)));
            // Another moment each time. Each of them has to hold.
            std::thread::sleep(Duration::from_micros(300 * round));
            allow(&server, &pretend.id, false);
            asking.join().unwrap()
        });
        for given in new.iter().filter_map(Value::as_str).chain([key.as_str()]) {
            assert_eq!(get(port, "/about", given), 401);
        }
        for socket in opening {
            let mut socket = socket.await.unwrap();
            let end = async { while socket.message().await.is_some() {} };
            let end = tokio::time::timeout(PATIENCE, end).await;
            assert!(end.is_ok(), "a WebSocket stayed open in round {round}");
        }
    }
}

/// A signature should count for what was signed. Home signs this one every 30 seconds.
#[tokio::test]
async fn a_signed_request_to_copy_settings_should_not_give_a_pass() {
    let server = Machine::new("hetzner-1");
    let pretend = let_in(&server, 7);
    let copy = pretend.sync_body(&pretend.challenge(), &[]);
    let signature = signed(&pretend.key, "ade-request-1\n/machine/sync\n", &copy);
    // Someone on the way sends it to another path.
    let answer = pretend.send("/machine/pass", &copy, &[("ade-signature", &signature)]);
    assert_eq!(answer.status, 403, "{}", answer.body);
}

#[tokio::test]
async fn a_split_history_should_end_everything() {
    let server = Machine::new("hetzner-1");
    let mut pretend = let_in(&server, 7);
    let other = let_in(&server, 8);
    let kept = pass(&other);
    let pass_of_it = pass(&pretend);
    let pass_of_it = pass_of_it.as_str().unwrap();
    let mut socket = Socket::open(server.port, None).await.unwrap();
    socket
        .send(json!({ "type": "hello", "token": pass_of_it }))
        .await;
    assert_eq!(socket.next().await.unwrap()["type"], "ready");
    socket.open_terminal(1, "shell").await;
    socket.type_text(1, "echo pid-$$-end\n").await;
    let seen = socket.read_until(1, "-end\r\n").await;
    let pid = seen.rsplit("pid-").next().unwrap();
    let pid = pid.split('-').next().unwrap().to_owned();

    let one = pretend.sign(&pretend.change(1, "setting/a", json!(1)));
    let two = pretend.sign(&pretend.change(1, "setting/a", json!(2)));
    pretend.give(std::slice::from_ref(&one));
    pretend.give(&[two]);
    pretend.previous = print_of(one["body"].as_str().unwrap());
    let code = loop {
        match socket.message().await {
            Some(Message::Close(Some(frame))) => break u16::from(frame.code),
            Some(_) => {}
            None => break 0,
        }
    };
    assert_eq!(code, 4401);
    assert_ends(&pid).await;
    assert_eq!(get(server.port, "/about", pass_of_it), 401);
    assert_eq!(pass(&pretend), Value::Null);
    // A yes does not help it, and the other machine keeps its pass.
    allow(&server, &pretend.id, true);
    assert_eq!(pass(&pretend), Value::Null);
    assert_eq!(get(server.port, "/about", kept.as_str().unwrap()), 200);
}

#[tokio::test]
async fn nothing_should_be_open_without_a_pass() {
    let server = Machine::new("hetzner-1");
    let pretend = let_in(&server, 7);
    let pass = pass(&pretend);
    let pass = pass.as_str().unwrap();
    for path in [
        "/agents",
        "/sessions",
        "/folder?path=/",
        "/images/x",
        "/variables",
        "/runs",
        "/computer",
        "/phones",
        "/about",
        "/shared",
        "/",
        "//sessions",
        "/health/",
        "/ws/",
        "/%77s",
        "/x/../sessions",
    ] {
        assert_eq!(raw(server.port, "GET", path, &[], "").status, 401, "{path}");
        let query = format!("{path}?token={pass}");
        assert_eq!(raw(server.port, "GET", &query, &[], "").status, 401);
    }
    for path in [
        "/shared/control",
        "/shared/invite",
        "/phones/code",
        "/images",
        "/servers/x/pass",
    ] {
        assert_eq!(
            raw(server.port, "POST", path, &[], "{}").status,
            401,
            "{path}"
        );
    }
    // Only for programs on that computer, in other spellings.
    for path in [
        "/mcp/",
        "//mcp",
        "/%6dcp",
        "/terminal/",
        "/terminal/run/",
        "/bench/memory",
        "/bench/drop",
    ] {
        for method in ["GET", "POST", "PUT"] {
            let auth = format!("Bearer {pass}");
            let answer = raw(server.port, method, path, &[("Authorization", &auth)], "{}");
            assert_eq!(answer.status, 404, "{method} {path}");
        }
    }
    // Two headers, and the scheme in another way.
    let auth = format!("Bearer {pass}");
    let two = [
        ("Authorization", "Bearer x"),
        ("Authorization", auth.as_str()),
    ];
    assert_eq!(raw(server.port, "GET", "/about", &two, "").status, 401);
}

#[tokio::test]
async fn a_machine_should_only_push_out_its_own_passes() {
    let server = Machine::new("hetzner-1");
    let (one, two) = (let_in(&server, 7), let_in(&server, 8));
    let kept = pass(&two);
    let first = pass(&one);
    for _ in 0..25 {
        assert!(pass(&one).is_string());
    }
    assert_eq!(get(server.port, "/about", first.as_str().unwrap()), 401);
    assert_eq!(get(server.port, "/about", kept.as_str().unwrap()), 200);
}

/// Turns off the app of this machine, over its own connection, which then closes without an answer.
fn turn_itself_off(server: &Machine, pretend: &Pretend, key: &str) {
    let no = json!({ "machine": pretend.id, "allowed": false }).to_string();
    let mut stream = TcpStream::connect(("127.0.0.1", server.port)).unwrap();
    write!(
        stream,
        "POST /shared/control HTTP/1.1\r\nHost: x\r\nAuthorization: Bearer {key}\r\n\
         Content-Type: application/json\r\nContent-Length: {}\r\n\r\n{no}",
        no.len()
    )
    .unwrap();
    assert!(is_closed(&mut stream));
}

/// "A no counts at once, also when it can't be saved [...] the server tries again until it is saved."
/// Here the request is cut off by its own no, before anybody knows that it was not saved.
#[tokio::test]
async fn a_no_of_the_app_itself_should_be_saved_later_on_a_full_disk() {
    let server = Machine::new("hetzner-1");
    let pretend = let_in(&server, 7);
    let key = pass(&pretend).as_str().unwrap().to_owned();
    let file = server.folder.path().join("ade.sqlite3");
    let other = rusqlite::Connection::open(&file).unwrap();
    other.execute_batch("BEGIN IMMEDIATE").unwrap();
    turn_itself_off(&server, &pretend, &key);
    assert_eq!(pass(&pretend), Value::Null);
    // Longer than SQLite waits for the other one.
    tokio::time::sleep(Duration::from_secs(8)).await;
    other.execute_batch("ROLLBACK").unwrap();
    drop(other);
    assert_eq!(machine_of(&server.shared(), &pretend.id)["control"], false);
    until_saved(&file, &pretend.id).await;
}

/// The same, and no restart is needed: any other write that fails makes the server read the old yes.
#[tokio::test]
async fn a_no_of_the_app_itself_should_count_after_another_failed_write() {
    let server = Machine::new("hetzner-1");
    let pretend = let_in(&server, 7);
    let key = pass(&pretend).as_str().unwrap().to_owned();
    let other = rusqlite::Connection::open(server.folder.path().join("ade.sqlite3")).unwrap();
    other.execute_batch("BEGIN IMMEDIATE").unwrap();
    turn_itself_off(&server, &pretend, &key);
    let setting = json!({ "item": "setting/news", "content": "x" });
    assert_eq!(
        server.server().try_post("/shared/items", &setting).status,
        500
    );
    assert_eq!(
        pass(&pretend),
        Value::Null,
        "the old yes is back without a restart"
    );
}

/// The app at home closes, or is reloaded, while the disk hangs.
#[tokio::test]
async fn a_no_should_be_saved_later_when_its_app_closes_before_the_answer() {
    let server = Machine::new("hetzner-1");
    let pretend = let_in(&server, 7);
    let pass = pass(&pretend);
    let pass = pass.as_str().unwrap();
    let file = server.folder.path().join("ade.sqlite3");
    let other = rusqlite::Connection::open(&file).unwrap();
    other.execute_batch("BEGIN IMMEDIATE").unwrap();
    let no = json!({ "machine": pretend.id, "allowed": false }).to_string();
    let own = server.server();
    let mut stream = TcpStream::connect(("127.0.0.1", own.port)).unwrap();
    write!(
        stream,
        "POST /shared/control HTTP/1.1\r\nHost: 127.0.0.1\r\nAuthorization: Bearer {}\r\n\
         Content-Type: application/json\r\nContent-Length: {}\r\n\r\n{no}",
        own.token,
        no.len()
    )
    .unwrap();
    let ends = Instant::now() + PATIENCE;
    let auth = format!("Bearer {pass}");
    let about = || {
        let headers = [("Authorization", &*auth)];
        raw_unless_cut(server.port, "GET", "/about", &headers, b"")
    };
    while about().is_none_or(|answer| answer.status != 401) {
        assert!(Instant::now() < ends, "the no never counted");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    // The server works on it, and its answer waits for the disk. A request that nobody read yet is
    // lost when its app closes, and then nobody was told that it counts.
    drop(stream);
    tokio::time::sleep(Duration::from_secs(8)).await;
    other.execute_batch("ROLLBACK").unwrap();
    drop(other);
    until_saved(&file, &pretend.id).await;
}

/// "A machine that is removed from the group loses this as soon as this server hears of the removal."
#[tokio::test]
async fn a_removed_machine_should_stay_out_on_a_full_disk() {
    let server = Machine::new("hetzner-1");
    let pretend = let_in(&server, 7);
    let mut third = Pretend::new(8, &server);
    third.join(&server.invite());
    assert!(pass(&pretend).is_string());
    let other = rusqlite::Connection::open(server.folder.path().join("ade.sqlite3")).unwrap();
    other.execute_batch("BEGIN IMMEDIATE").unwrap();
    // Another computer removed it, and tells this one.
    let gone = third.sign(&third.change(
        1,
        &format!("machine/{}", pretend.id),
        json!({ "removed": true }),
    ));
    let answer = third.give_raw(std::slice::from_ref(&gone));
    assert_eq!(answer.status, 500, "{}", answer.body);
    let body = body(&pretend);
    let again = pretend.send("/machine/pass", &body, &[]);
    assert!(
        again.status != 200 || pretend.read(&again)["pass"].is_null(),
        "{}",
        again.body
    );
}

/// "[...] and once more when it stops." And a yes that can't be saved does not end that.
#[tokio::test]
async fn a_no_should_be_saved_when_the_server_stops() {
    let mut server = Machine::new("hetzner-1");
    let pretend = let_in(&server, 7);
    let other = rusqlite::Connection::open(server.folder.path().join("ade.sqlite3")).unwrap();
    other.execute_batch("BEGIN IMMEDIATE").unwrap();
    let say = |allowed: bool| {
        let body = json!({ "machine": pretend.id, "allowed": allowed });
        server.server().try_post("/shared/control", &body)
    };
    assert_eq!(say(false).status, 500);
    assert_eq!(say(true).status, 500);
    assert_eq!(pass(&pretend), Value::Null);
    other.execute_batch("ROLLBACK").unwrap();
    server.server().signal("-TERM");
    let pid = server.server().child.id().to_string();
    // An ended child is listed as defunct until somebody waits for it.
    for _ in 0..200 {
        let command = command_of(&pid);
        if command.trim().is_empty() || command.contains("defunct") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let command = command_of(&pid);
    assert!(
        command.trim().is_empty() || command.contains("defunct"),
        "still running: {command}"
    );
    server.stop();
    server.start();
    assert_eq!(pass(&pretend), Value::Null);
}
