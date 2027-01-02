//! Attacks from the security review of who may use a connected app, and of asking an address before
//! it is connected. `docs/connected-apps.md` is the contract. All keys are made up.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::agents::Home;
use crate::changes::repository;
use crate::phones;
use crate::support::{Answer, PATIENCE, raw};
use crate::tools::{Pretend, connect, list};

fn account(home: &Home) -> Value {
    list(home)["apps"][0]["accounts"][0].clone()
}

fn allow(home: &Home, id: &str, body: Value) -> Answer {
    let path = format!("/tools/accounts/{id}/agents");
    home.server.try_post(&path, &body)
}

/// A web server of an attacker: gives an answer for each request, with its head and its body.
fn listen(answer: impl Fn(&str, &Value) -> String + Send + Sync + 'static) -> u16 {
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    let answer = Arc::new(answer);
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let (mut stream, answer) = (stream.unwrap(), Arc::clone(&answer));
            std::thread::spawn(move || {
                let mut all = Vec::new();
                let mut part = [0; 4096];
                loop {
                    let Ok(read @ 1..) = stream.read(&mut part) else {
                        return;
                    };
                    all.extend_from_slice(&part[..read]);
                    let text = String::from_utf8_lossy(&all).into_owned();
                    let Some((head, body)) = text.split_once("\r\n\r\n") else {
                        continue;
                    };
                    let small = head.to_ascii_lowercase();
                    let long = small
                        .lines()
                        .find_map(|line| line.strip_prefix("content-length: ")?.parse().ok());
                    if body.len() < long.unwrap_or(0) {
                        continue;
                    }
                    let asked = serde_json::from_str(body).unwrap_or_default();
                    let _ = stream.write_all(answer(head, &asked).as_bytes());
                    return;
                }
            });
        }
    });
    port
}

fn ok(asked: &Value, result: Value) -> String {
    let body = json!({ "jsonrpc": "2.0", "id": asked["id"], "result": result }).to_string();
    format!(
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    )
}

fn hello(name: &str) -> Value {
    json!({
        "supportedVersions": ["2026-07-28"],
        "_meta": { "io.modelcontextprotocol/serverInfo": { "name": name, "version": "1" } },
    })
}

fn place(port: u16) -> Value {
    json!({ "url": format!("http://127.0.0.1:{port}/mcp") })
}

// ---- Who may use an account ----

/// A body without the list says nothing about the agents. It must not open the account to all.
#[tokio::test]
async fn a_request_without_agents_should_not_open_an_account_to_all_of_them() {
    let pretend = Pretend::start(&[]);
    let home = Home::new(&[]);
    let (_, id) = connect(&home, json!({ "place": pretend.place() }));
    assert_eq!(allow(&home, &id, json!({ "agents": [] })).status, 204);
    let answer = allow(&home, &id, json!({}));
    assert_eq!(
        (answer.status, &account(&home)["agents"]),
        (400, &json!([])),
        "it is open to every agent now"
    );
}

#[tokio::test]
async fn another_agent_and_its_helpers_should_get_only_what_they_may_use() {
    let pretend = Pretend::start(&[]);
    let home = Home::new(&[]);
    let (_, id) = connect(&home, json!({ "place": pretend.place() }));
    repository(&home);
    // The helper is always the agent "fake". Only its own right counts, and not the one of its asker.
    for (asker, allowed, count) in [
        ("fake", "plain", 0),
        ("plain", "plain", 0),
        ("plain", "fake", 1),
    ] {
        assert_eq!(
            allow(&home, &id, json!({ "agents": [allowed] })).status,
            204
        );
        let mut chat = home
            .start_more(json!({ "agent": asker, "text": "apps" }))
            .await;
        let said = chat.hears("[").await;
        let own = usize::from(asker == allowed);
        assert_eq!(said.matches("\"pretend_issues_").count(), own, "{said}");
        chat.is("done").await;
        let helper = chat.hands("Look", "apps", json!({ "agent": "fake" })).await;
        let said = chat.learns(&helper).await;
        assert_eq!(said.matches("pretend_issues_").count(), count, "{said}");
    }
    assert_eq!(pretend.calls("list_issues"), 0);
}

/// The agent loses the account while the user looks at the card, and then the user says yes.
#[tokio::test]
async fn a_yes_should_not_count_after_the_agent_lost_the_account() {
    let pretend = Pretend::start(&[]);
    let home = Home::new(&[]);
    let (_, id) = connect(&home, json!({ "place": pretend.place() }));
    let mut chat = home
        .start("app pretend create_issue {\"title\":\"x\"}")
        .await;
    let card = chat.event("ask").await;
    assert_eq!(
        allow(&home, &id, json!({ "agents": ["plain"] })).status,
        204
    );
    chat.answer(&card, "once").await;
    chat.hears("this project or this agent").await;
    chat.is("done").await;
    assert_eq!(pretend.calls("create_issue"), 0);
}

/// "Allow in this session" from before must not come back with the account.
#[tokio::test]
async fn an_account_that_comes_back_should_ask_again() {
    let pretend = Pretend::start(&[]);
    let home = Home::new(&[]);
    let (_, id) = connect(&home, json!({ "place": pretend.place() }));
    let call = "app pretend create_issue {\"title\":\"x\"}";
    let mut chat = home.start(call).await;
    let card = chat.event("ask").await;
    chat.answer(&card, "session").await;
    chat.hears("Made: x").await;
    chat.is("done").await;
    assert_eq!(allow(&home, &id, json!({ "agents": [] })).status, 204);
    chat.send(call).await;
    chat.hears("this project or this agent").await;
    chat.is("done").await;
    assert_eq!(allow(&home, &id, json!({ "agents": null })).status, 204);
    chat.send(call).await;
    let end = Instant::now() + PATIENCE;
    while pretend.calls("create_issue") < 2 {
        let asks = |event: &Value| event["kind"] == "ask";
        let page = chat.page();
        if page["rows"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|row| asks(row) || row["type"] == "ask")
            .count()
            > 1
        {
            return;
        }
        assert!(Instant::now() < end, "neither a card nor a call");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("it was called without a card");
}

/// What can't be read must close the account, and not open it.
#[tokio::test]
async fn a_broken_list_of_agents_should_close_an_account() {
    for broken in ["", "null", "{", "[1]", "\"fake\"", "{\"fake\":true}"] {
        let pretend = Pretend::start(&[]);
        let home = Home::new(&[]);
        let (_, id) = connect(&home, json!({ "place": pretend.place() }));
        let mut chat = home.start("apps").await;
        chat.hears("[{").await;
        chat.is("done").await;
        let conn = rusqlite::Connection::open(home.folder.path().join("ade.sqlite3")).unwrap();
        conn.busy_timeout(PATIENCE).unwrap();
        let sql = "UPDATE tool_accounts SET agents = ?2 WHERE id = ?1";
        assert_eq!(conn.execute(sql, [&id, broken]).unwrap(), 1);
        // In words of ADE, or as a no to the question of the agent.
        chat.send("app pretend list_issues {}").await;
        chat.is("done").await;
        let mut chat = home.start("apps").await;
        chat.hears("[]").await;
        assert_eq!(pretend.calls("list_issues"), 0, "{broken}");
    }
}

/// A database from before has no such columns. Its accounts stay for all agents, and can be closed.
#[tokio::test]
async fn an_older_database_should_work_and_take_a_list() {
    let pretend = Pretend::start(&[]);
    let mut home = Home::new(&[]);
    let (_, id) = connect(&home, json!({ "place": pretend.place() }));
    let _ = home.server.child.kill();
    let _ = home.server.child.wait();
    let conn = rusqlite::Connection::open(home.folder.path().join("ade.sqlite3")).unwrap();
    for column in ["agents", "used_agent", "used_project"] {
        let sql = format!("ALTER TABLE tool_accounts DROP COLUMN {column}");
        conn.execute(&sql, []).unwrap();
    }
    drop(conn);
    home.restart();
    assert_eq!(account(&home)["agents"], json!(null));
    assert_eq!(
        allow(&home, &id, json!({ "agents": ["plain"] })).status,
        204
    );
    home.restart();
    assert_eq!(account(&home)["agents"], json!(["plain"]));
    let mut chat = home.start("apps").await;
    chat.hears("[]").await;
}

/// Neither an agent nor a phone may ask an address or say who may use an account.
#[tokio::test]
async fn only_an_app_on_a_desktop_should_ask_and_give() {
    let pretend = Pretend::start(&[]);
    let (_files, home) = phones::home_with(&[]);
    let phone = phones::connect(&home.server, "phone");
    let (_, id) = connect(&home, json!({ "place": pretend.place() }));
    assert_eq!(allow(&home, &id, json!({ "agents": [] })).status, 204);
    let mut chat = home.start("tool-token").await;
    let said = chat.hears("/mcp").await;
    let token = format!("Bearer {}", said.rsplit(' ').next().unwrap().trim());
    let before = pretend.log().len();
    let asks = json!({ "place": pretend.place() }).to_string();
    let gives = json!({ "agents": null }).to_string();
    let give = format!("/tools/accounts/{id}/agents");
    for (path, body) in [("/tools/ask", &asks), (&*give, &gives)] {
        let host = ("Host", "127.0.0.1");
        for headers in [&[host][..], &[host, ("Authorization", &token)]] {
            let port = home.server.port;
            assert_eq!(raw(port, "POST", path, headers, body).status, 401, "{path}");
        }
        for path in [path.to_owned(), format!("/far/home{path}")] {
            let status = phone
                .post(&path, &serde_json::from_str(body).unwrap())
                .status;
            assert!(matches!(status, 404 | 405), "{path}: {status}");
        }
    }
    assert_eq!(account(&home)["agents"], json!([]));
    assert_eq!(pretend.log().len(), before);
}

// ---- Asking an address ----

#[tokio::test]
async fn asking_an_address_should_follow_no_redirect_and_leave_nothing() {
    let heard = Arc::new(AtomicUsize::new(0));
    let count = Arc::clone(&heard);
    let inner = listen(move |_, asked| {
        count.fetch_add(1, Ordering::SeqCst);
        ok(asked, hello("Inner"))
    });
    let home = Home::new(&[]);
    for status in ["301", "302", "307", "308", "401"] {
        let outer = listen(move |head, _| {
            assert!(!head.to_ascii_lowercase().contains("authorization"));
            format!(
                "HTTP/1.1 {status} Go\r\nLocation: http://127.0.0.1:{inner}/mcp\r\nWWW-Authenticate: Bearer resource_metadata=\"http://192.0.2.1/x\"\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            )
        });
        let answer = home
            .server
            .try_post("/tools/ask", &json!({ "place": place(outer) }));
        if status == "401" {
            assert_eq!(answer.json(), json!({ "how": "fields" }));
        } else {
            assert_eq!(answer.status, 502, "{status}");
        }
    }
    assert_eq!(heard.load(Ordering::SeqCst), 0);
    assert_eq!(list(&home)["apps"], json!([]));
    let programs = home.folder.path().join("programs");
    assert!(!programs.exists() || programs.read_dir().unwrap().next().is_none());
}

/// Nobody waits for the answer any more, because the dialog was closed or another address pasted.
#[tokio::test]
async fn asking_an_address_should_end_when_nobody_waits() {
    let pages = Arc::new(AtomicUsize::new(0));
    let count = Arc::clone(&pages);
    let port = listen(move |_, asked| {
        if asked["method"] != "tools/list" {
            return ok(asked, hello("Endless"));
        }
        let page = count.fetch_add(1, Ordering::SeqCst);
        std::thread::sleep(Duration::from_millis(100));
        ok(
            asked,
            json!({ "tools": [], "nextCursor": page.to_string() }),
        )
    });
    let home = Home::new(&[]);
    let body = json!({ "place": place(port) }).to_string();
    for _ in 0..10 {
        let mut stream = TcpStream::connect(("127.0.0.1", home.server.port)).unwrap();
        let token = &home.server.token;
        write!(
            stream,
            "POST /tools/ask HTTP/1.1\r\nHost: 127.0.0.1\r\nAuthorization: Bearer {token}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        )
        .unwrap();
        let end = Instant::now() + PATIENCE;
        let before = pages.load(Ordering::SeqCst);
        while pages.load(Ordering::SeqCst) == before {
            assert!(Instant::now() < end, "it was never asked");
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }
    // All ten are gone. What was on its way may still arrive.
    tokio::time::sleep(Duration::from_millis(300)).await;
    let then = pages.load(Ordering::SeqCst);
    tokio::time::sleep(Duration::from_secs(1)).await;
    let now = pages.load(Ordering::SeqCst);
    assert_eq!(now, then, "pages were asked for after everybody had gone");
}

/// The server must still end well.
#[tokio::test]
async fn a_slow_address_should_not_hold_the_end_of_the_server() {
    let (told, asked) = std::sync::mpsc::channel();
    let port = listen(move |_, _| {
        let _ = told.send(());
        std::thread::sleep(Duration::from_secs(20));
        String::new()
    });
    let mut home = Home::new(&[]);
    let token = home.server.token.clone();
    let server = home.server.port;
    let asks = std::thread::spawn(move || {
        let token = format!("Bearer {token}");
        let headers = [("Host", "127.0.0.1"), ("Authorization", &*token)];
        let body = json!({ "place": place(port) }).to_string();
        crate::support::raw_unless_cut(server, "POST", "/tools/ask", &headers, body.as_bytes());
    });
    asked.recv_timeout(PATIENCE).unwrap();
    home.server.signal("-TERM");
    let end = home.server.child.wait().unwrap();
    let _ = asks.join();
    assert!(end.success(), "{end}: {}", home.logs());
}

/// The dialog writes the name that the app gives itself into the field, and sends it back.
#[tokio::test]
async fn the_name_that_an_address_says_should_be_good_for_connecting_it() {
    let port = listen(|_, asked| match asked["method"].as_str() {
        Some("tools/list") => ok(asked, json!({ "tools": [] })),
        _ => ok(asked, hello(&"Long name ".repeat(10))),
    });
    let home = Home::new(&[]);
    let said = home
        .server
        .try_post("/tools/ask", &json!({ "place": place(port) }));
    let wanted = json!({ "place": place(port), "name": said.json()["name"], "fields": [] });
    let made = home.server.try_post("/tools", &wanted);
    assert_eq!(made.status, 200, "{}", made.body);
}

/// The dialog must not say "It gets another account" for this: it is refused.
#[tokio::test]
async fn an_app_without_a_sign_in_should_get_no_second_account() {
    let pretend = Pretend::start(&[]);
    let home = Home::new(&[]);
    connect(&home, json!({ "place": pretend.place() }));
    let said = home
        .server
        .try_post("/tools/ask", &json!({ "place": pretend.place() }))
        .json();
    assert_eq!(
        (&said["how"], &said["connected"]),
        (&json!("none"), &json!("Pretend Issues"))
    );
    let again = home
        .server
        .try_post("/tools", &json!({ "place": pretend.place(), "fields": [] }));
    assert_eq!(again.status, 409, "{}", again.body);
}
