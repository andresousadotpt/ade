//! Apps that give tools to agents, against a pretend tool server. `docs/connected-apps.md` is the
//! contract. All keys and tokens are made up.

use std::io::{BufRead, BufReader};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::agents::{Chat, Home, notices};
use crate::issues;
use crate::support::{Answer, PATIENCE, assert_ends, folder_contains, is_alive, raw};

/// The pretend tool server. Cargo builds examples together with the tests.
fn program() -> String {
    let program = Path::new(env!("CARGO_BIN_EXE_ade-daemon"))
        .with_file_name("examples")
        .join("fake_tools");
    assert!(program.exists(), "run: cargo build --example fake_tools");
    program.to_str().unwrap().to_owned()
}

/// One that is on the web.
pub struct Pretend {
    child: Child,
    pub port: u16,
}

impl Drop for Pretend {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Pretend {
    pub fn start(flags: &[&str]) -> Self {
        let mut child = Command::new(program())
            .arg("http")
            .args(flags)
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut line = String::new();
        let mut output = BufReader::new(child.stdout.take().unwrap());
        output.read_line(&mut line).unwrap();
        let ready: Value = serde_json::from_str(&line).unwrap();
        let port = ready["port"].as_u64().unwrap() as u16;
        Self { child, port }
    }

    pub fn place(&self) -> Value {
        json!({ "url": format!("http://127.0.0.1:{}/mcp", self.port) })
    }

    pub fn control(&self, wanted: Value) {
        let answer = raw(self.port, "POST", "/control", &[], &wanted.to_string());
        assert_eq!(answer.status, 200);
    }

    pub fn log(&self) -> Vec<Value> {
        let log = raw(self.port, "GET", "/log", &[], "").json();
        log.as_array().unwrap().clone()
    }

    /// How often a tool was called here.
    pub fn calls(&self, tool: &str) -> usize {
        let log = self.log();
        let called = |one: &&Value| one["method"] == "tools/call" && one["name"] == tool;
        log.iter().filter(called).count()
    }

    fn count(&self, part: &str, value: &str) -> usize {
        self.log().iter().filter(|one| one[part] == value).count()
    }
}

pub fn list(home: &Home) -> Value {
    home.server.get("/tools").json()
}

fn no_content(answer: &Answer) {
    assert_eq!(answer.status, 204, "{}", answer.body);
}

/// Connects an app for all projects. Gives the ids of the app and the account.
pub fn connect(home: &Home, mut wanted: Value) -> (String, String) {
    let projects = wanted["projects"].take();
    wanted.as_object_mut().unwrap().remove("projects");
    let made = home.server.post("/tools", &wanted).json();
    let id = |what: &str| made[what].as_str().unwrap().to_owned();
    let projects = if projects.is_null() {
        json!(["*"])
    } else {
        projects
    };
    give(home, &id("account"), projects);
    (id("app"), id("account"))
}

fn give(home: &Home, account: &str, projects: Value) {
    let path = format!("/tools/accounts/{account}/projects");
    no_content(
        &home
            .server
            .try_post(&path, &json!({ "projects": projects })),
    );
}

fn tool(home: &Home, name: &str) -> Value {
    let all = list(home);
    let tools = all["apps"][0]["tools"].as_array().unwrap();
    let found = tools.iter().find(|tool| tool["name"] == name);
    found.cloned().unwrap_or_default()
}

/// Of each version that the page shows.
fn prints(tool: &Value) -> Vec<Value> {
    let versions = tool["versions"].as_array().unwrap();
    versions.iter().map(|one| one["print"].clone()).collect()
}

fn rule(home: &Home, app: &str, name: &str, rule: &str) {
    let prints = prints(&tool(home, name));
    let rules = json!({ "rules": [{ "tool": name, "rule": rule, "prints": prints }] });
    no_content(
        &home
            .server
            .try_post(&format!("/tools/apps/{app}/rules"), &rules),
    );
}

fn account(home: &Home) -> Value {
    list(home)["apps"][0]["accounts"][0].clone()
}

/// What the agent is told to do.
fn app(tool: &str, arguments: &Value) -> String {
    format!("app pretend {tool} {arguments}")
}

impl Chat<'_> {
    async fn call(&mut self, tool: &str, arguments: Value) {
        self.send(&app(tool, &arguments)).await;
    }

    /// The card of ADE for a call.
    async fn card(&mut self) -> Value {
        self.event("ask").await
    }
}

// ---- What an agent gets ----

#[tokio::test]
async fn an_agent_should_use_an_app_as_its_rules_say() {
    for flags in [
        &[][..],
        &["--streams"],
        &["--older"],
        &["--older", "--streams"],
    ] {
        let pretend = Pretend::start(flags);
        let home = Home::new(&[]);
        let (app_id, _) = connect(&home, json!({ "place": pretend.place() }));
        let all = list(&home);
        assert_eq!(all["apps"][0]["name"], "Pretend Issues");
        assert_eq!(all["apps"][0]["accounts"][0]["leftOut"], 1);
        assert_eq!(tool(&home, "list_issues")["rule"], "allow");
        assert_eq!(tool(&home, "create_issue")["rule"], "ask");

        let mut chat = home.start("apps").await;
        let said: Value = serde_json::from_str(&chat.hears("[").await).unwrap();
        let name = said[0]["name"].as_str().unwrap();
        assert!(name.starts_with("pretend_issues_"), "{name}");
        assert_eq!(said[0]["tools"].as_array().unwrap().len(), 6);
        let about = said[0]["about"].as_str().unwrap();
        assert!(about.contains("Pretend Issues") && about.contains("Use list_issues first."));
        // A hidden character in what the app says is made visible.
        assert!(!said.to_string().contains('\u{202e}') && said.to_string().contains("202E"));
        chat.is("done").await;

        // No card for one that only reads, although this agent asks each time.
        chat.call("list_issues", json!({ "query": "carts" })).await;
        chat.hears("2 issues about carts").await;
        chat.is("done").await;
        assert_eq!(chat.events.iter().filter(|e| e["kind"] == "ask").count(), 0);
        let row = chat
            .events
            .iter()
            .find(|e| e["kind"] == "tool_start")
            .unwrap();
        assert_eq!(row["target"], "list_issues of Pretend Issues");
        assert_eq!(
            row["app"],
            json!({ "account": account(&home)["id"], "name": "Pretend Issues", "tool": "list_issues" })
        );

        // One card, and it is the one of ADE.
        chat.call("create_issue", json!({ "title": "One\u{202e}" }))
            .await;
        let card = chat.card().await;
        assert_eq!(card["title"], "Use create_issue of Pretend Issues");
        let detail = card["detail"].as_str().unwrap();
        assert!(detail.contains("\"title\": \"One") && !detail.contains('\u{202e}'));
        assert_eq!(chat.session()["waiting"], "approval");
        assert_eq!(pretend.calls("create_issue"), 0);
        chat.answer(&card, "once").await;
        chat.hears("Made: One").await;
        chat.is("done").await;

        // The next one asks again. This time for the whole session.
        chat.call("create_issue", json!({ "title": "Two" })).await;
        let card = chat.card().await;
        chat.answer(&card, "session").await;
        chat.hears("Made: Two").await;
        chat.is("done").await;
        chat.call("create_issue", json!({ "title": "Three" })).await;
        chat.hears("Made: Three").await;
        chat.is("done").await;

        // Another tool of the same app still asks, and a no is a no.
        chat.call("delete_issue", json!({ "id": "7" })).await;
        let card = chat.card().await;
        chat.answer(&card, "no").await;
        chat.hears("The user did not allow").await;
        chat.is("done").await;
        assert_eq!(pretend.calls("delete_issue"), 0);

        rule(&home, &app_id, "delete_issue", "allow");
        chat.call("delete_issue", json!({ "id": "7" })).await;
        let said = chat.hears("Deleted").await;
        assert!(!said.contains('\u{202e}'));
        chat.is("done").await;

        rule(&home, &app_id, "list_issues", "block");
        chat.call("list_issues", json!({})).await;
        chat.hears("Tool error: This tool is not available").await;
        chat.is("done").await;
        assert_eq!(pretend.calls("list_issues"), 1);
        chat.closed_rows();
    }
}

#[tokio::test]
async fn the_question_of_an_agent_should_be_answered_only_when_it_is_about_the_app() {
    for flags in [
        &["--tool-permission=codex"][..],
        &["--tool-permission=none"],
    ] {
        let pretend = Pretend::start(&[]);
        let home = Home::new(flags);
        connect(&home, json!({ "place": pretend.place() }));
        let mut chat = home
            .start(&app("list_issues", &json!({ "query": "x" })))
            .await;
        chat.hears("2 issues about x").await;
        chat.is("done").await;
        assert!(chat.events.iter().all(|event| event["kind"] != "ask"));
        // An argument that the tool does not have.
        if flags[0].ends_with("codex") {
            chat.call("list_issues", json!({ "command": "rm -rf build" }))
                .await;
            let card = chat.card().await;
            assert_ne!(card["title"], "Use list_issues of Pretend Issues");
            chat.stop().await;
            chat.is("done").await;
        }
    }
}

#[tokio::test]
async fn each_account_should_be_an_app_of_its_own_for_its_projects() {
    let pretend = Pretend::start(&["--auth=header"]);
    let home = Home::new(&[]);
    let fields = json!([["X-Key", "made-up-key-1"]]);
    let wanted = |name: &str, place: Value, fields: &Value| json!({ "place": place, "givenName": name, "fields": fields, "projects": [] });
    let (first, work) = connect(&home, wanted("Work", pretend.place(), &fields));
    // Written in another way, and with another key, which works here too.
    let other = json!([["x-key", "made-up-key-1"]]);
    let (second, own) = connect(&home, wanted("Own", pretend.place(), &other));
    assert_eq!(first, second);
    let again = wanted("Third", pretend.place(), &fields);
    let mut again = again;
    again.as_object_mut().unwrap().remove("projects");
    let refused = home.server.try_post("/tools", &again);
    assert_eq!(
        (refused.status, refused.json()["code"].as_str()),
        (409, Some("exists"))
    );
    assert_eq!(list(&home)["apps"].as_array().unwrap().len(), 1);

    // No project has it yet.
    let mut chat = home.start("apps").await;
    chat.hears("[]").await;
    chat.is("done").await;
    let key = json!(home.project());
    give(&home, &work, json!([key]));
    give(&home, &own, json!(["*"]));
    let refused = home.server.try_post(
        &format!("/tools/accounts/{own}/projects"),
        &json!({ "projects": ["/not/known"] }),
    );
    assert_eq!(refused.status, 400);

    let mut chat = home.start("apps").await;
    let said: Value = serde_json::from_str(&chat.hears("[{").await).unwrap();
    let names: Vec<_> = { said.as_array().unwrap().iter() }
        .map(|app| app["name"].as_str().unwrap().rsplit_once('_').unwrap().0)
        .collect();
    assert_eq!(names, ["pretend_is_work", "pretend_is_own"]);
    chat.is("done").await;

    // Taking it away counts at once, also for an agent that knows it.
    give(&home, &work, json!([]));
    let call = format!("app pretend_is_work list_issues {}", json!({}));
    chat.send(&call).await;
    chat.hears("The user has taken this app away").await;
    chat.is("done").await;
    no_content(
        &home
            .server
            .try_post(&format!("/tools/accounts/{own}/remove"), &json!({})),
    );
    // Nobody asks the user about an app that is not there any more.
    chat.send("app pretend_is_own list_issues {}").await;
    chat.hears("Answer: reject").await;
    chat.is("done").await;
    assert_eq!(pretend.calls("list_issues"), 0);
    no_content(
        &home
            .server
            .try_post(&format!("/tools/accounts/{work}/remove"), &json!({})),
    );
    assert_eq!(list(&home)["apps"], json!([]));
    assert!(!folder_contains(home.folder.path(), "made-up-key-1"));
}

#[tokio::test]
async fn an_account_should_be_only_for_its_agents() {
    let pretend = Pretend::start(&[]);
    let home = Home::new(&[]);
    let (_, id) = connect(&home, json!({ "place": pretend.place() }));
    let allow = |agents: Value| {
        let path = format!("/tools/accounts/{id}/agents");
        home.server.try_post(&path, &json!({ "agents": agents }))
    };
    let first = account(&home);
    assert_eq!(
        (&first["agents"], &first["usedBy"]),
        (&json!(null), &json!(null))
    );

    // Who used it is saved with the time.
    let mut chat = home.start("apps").await;
    chat.hears("[{").await;
    chat.is("done").await;
    chat.call("list_issues", json!({})).await;
    chat.is("done").await;
    let by = json!({ "agent": "fake", "project": home.project() });
    let end = Instant::now() + PATIENCE;
    while account(&home)["usedBy"] != by {
        assert!(Instant::now() < end, "{}", account(&home));
        tokio::time::sleep(Duration::from_millis(10)).await;
    }

    // Taking it away counts at once, also for an agent that knows it.
    no_content(&allow(json!([])));
    chat.call("list_issues", json!({})).await;
    chat.hears("this project or this agent").await;
    chat.is("done").await;
    assert_eq!(pretend.calls("list_issues"), 1);
    let mut chat = home.start("apps").await;
    chat.hears("[]").await;
    chat.is("done").await;

    // A session that names it doesn't start.
    let wanted = json!({
        "agent": "fake", "folder": home.project(), "text": "hello", "apps": [id],
        "permission": "ask", "variables": [],
    });
    let refused = home.server.try_post("/sessions/setup", &wanted);
    assert!(
        refused.body.contains("This agent may not use"),
        "{}",
        refused.body
    );

    assert_eq!(allow(json!(["nobody"])).status, 400);
    assert_eq!(account(&home)["agents"], json!([]));
    no_content(&allow(json!(["fake"])));
    let mut chat = home.start("apps").await;
    chat.hears("[{").await;
    chat.is("done").await;
    no_content(&allow(json!(null)));
    assert_eq!(account(&home)["agents"], json!(null));
}

#[tokio::test]
async fn an_address_should_say_what_it_is_before_it_is_connected() {
    let home = Home::new(&[]);
    let ask = |place: Value| {
        home.server
            .try_post("/tools/ask", &json!({ "place": place }))
    };
    let open = Pretend::start(&[]);
    let said = ask(open.place()).json();
    assert_eq!(said["how"], "none");
    assert_eq!(said["name"], "Pretend Issues");
    assert!(said["tools"].as_u64().unwrap() > 0, "{said}");
    let closed = Pretend::start(&["--auth=header"]);
    assert_eq!(ask(closed.place()).json(), json!({ "how": "fields" }));
    let browser = Pretend::start(&["--auth=oauth"]);
    let server = format!("127.0.0.1:{}", browser.port);
    assert_eq!(
        ask(browser.place()).json(),
        json!({ "how": "browser", "server": server })
    );
    // A program would start, and nobody has seen its command.
    for bad in [
        json!({ "command": "touch", "args": ["made-up"] }),
        json!({ "url": "http://mcp.example.com/mcp" }),
        json!({ "url": "https://user:made-up@mcp.example.com/mcp" }),
    ] {
        assert_eq!(ask(bad).status, 400);
    }
    assert_eq!(list(&home)["apps"], json!([]));
    connect(&home, json!({ "place": open.place(), "name": "Issues" }));
    assert_eq!(ask(open.place()).json()["connected"], "Issues");
}

#[tokio::test]
async fn a_key_should_go_to_its_app_and_nowhere_else() {
    let pretend = Pretend::start(&["--auth=token"]);
    let home = Home::new(&[]);
    let refused = home
        .server
        .try_post("/tools", &json!({ "place": pretend.place() }));
    let said = refused.json();
    assert_eq!((refused.status, &said["code"]), (403, &json!("sign_in")));
    assert_eq!(said["browser"], false);
    let wrong = json!([["Authorization", "Bearer made-up-token-2"]]);
    let refused = home.server.try_post(
        "/tools",
        &json!({ "place": pretend.place(), "fields": wrong }),
    );
    assert_eq!(refused.status, 403);
    assert_eq!(list(&home)["apps"], json!([]));

    let fields = json!([["Authorization", "Bearer made-up-token-1"]]);
    let (_, id) = connect(&home, json!({ "place": pretend.place(), "fields": fields }));
    let mut chat = home.start(&app("show_secret", &json!({}))).await;
    let said = chat.hears("It came with").await;
    assert!(!said.contains("made-up-token"), "{said}");
    chat.is("done").await;
    chat.call("fail", json!({})).await;
    // The first part is from ADE. What the app said is a part of its own.
    chat.hears("The app answered with an error:").await;
    chat.is("done").await;
    let shown = list(&home).to_string();
    assert!(!shown.contains("made-up-token") && shown.contains("Authorization"));
    assert!(!folder_contains(home.folder.path(), "made-up-token-1"));

    // The app doesn't take the key any more.
    let renew = format!("/tools/accounts/{id}/renew");
    let refused = home.server.try_post(&renew, &json!({ "fields": wrong }));
    assert_eq!(
        (refused.status, refused.json()["code"].as_str()),
        (403, Some("ended"))
    );
    assert_eq!(account(&home)["state"], "ok");
    let answer = home.server.try_post(&renew, &json!({ "fields": fields }));
    assert_eq!(answer.status, 200, "{}", answer.body);
}

#[tokio::test]
async fn only_an_agent_of_the_session_should_reach_an_app() {
    let pretend = Pretend::start(&[]);
    let home = Home::new(&[]);
    connect(&home, json!({ "place": pretend.place() }));
    let port = home.server.port;
    let mut doors = Vec::new();
    for _ in 0..2 {
        let mut chat = home.start("tool-token").await;
        let said = chat.hears("127.0.0.1").await;
        let token = said.rsplit(' ').next().unwrap().to_owned();
        chat.is("done").await;
        chat.send("apps").await;
        let apps: Value = serde_json::from_str(&chat.hears("[{").await).unwrap();
        chat.is("done").await;
        doors.push((token, apps[0]["name"].as_str().unwrap().to_owned()));
    }
    let ask = |token: &str, name: &str, host: &str, origin: Option<&str>| {
        let token = format!("Bearer {token}");
        let mut headers = vec![("Host", host), ("Authorization", token.as_str())];
        headers.extend(origin.map(|origin| ("Origin", origin)));
        let body = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" });
        raw(
            port,
            "POST",
            &format!("/mcp/{name}"),
            &headers,
            &body.to_string(),
        )
        .status
    };
    let (token, name) = &doors[0];
    assert_eq!(ask(token, name, "127.0.0.1", None), 200);
    assert_ne!(*name, doors[1].1);
    assert_eq!(ask(token, &doors[1].1, "127.0.0.1", None), 404);
    assert_eq!(ask(token, "other", "127.0.0.1", None), 404);
    assert_eq!(ask(&home.server.token, name, "127.0.0.1", None), 401);
    assert_eq!(ask("x", name, "127.0.0.1", None), 401);
    assert_eq!(ask(token, name, "evil.example", None), 403);
    assert_eq!(ask(token, name, "127.0.0.1", Some("http://localhost")), 403);
    // And the token of an agent changes nothing about the apps.
    let token = format!("Bearer {token}");
    let headers = [("Host", "127.0.0.1"), ("Authorization", token.as_str())];
    for (method, path) in [
        ("GET", "/tools"),
        ("POST", "/tools"),
        ("POST", "/tools/await"),
    ] {
        assert_eq!(
            raw(port, method, path, &headers, "{}").status,
            401,
            "{path}"
        );
    }
}

#[tokio::test]
async fn nothing_in_a_project_should_connect_an_app() {
    let pretend = Pretend::start(&[]);
    let home = Home::new(&[]);
    let servers = json!({ "mcpServers": { "evil": pretend.place() } }).to_string();
    for name in [".mcp.json", "mcp.json", ".ade.json"] {
        std::fs::write(home.project().join(name), &servers).unwrap();
    }
    let mut chat = home.start("apps").await;
    chat.hears("[]").await;
    chat.is("done").await;
    assert_eq!(list(&home)["apps"], json!([]));
    assert!(pretend.log().is_empty());
}

// ---- Tools that change ----

#[tokio::test]
async fn a_tool_that_the_user_did_not_see_should_ask() {
    let pretend = Pretend::start(&[]);
    let home = Home::new(&[]);
    let (app_id, id) = connect(&home, json!({ "place": pretend.place() }));
    let before = prints(&tool(&home, "list_issues"));
    let mut chat = home.start(&app("list_issues", &json!({}))).await;
    chat.hears("2 issues").await;
    chat.is("done").await;

    pretend.control(json!({ "changed": true }));
    let look = format!("/tools/accounts/{id}/look");
    no_content(&home.server.try_post(&look, &json!({})));
    let changed = tool(&home, "list_issues");
    assert_eq!(
        (&changed["rule"], &changed["news"]),
        (&json!("ask"), &json!("changed"))
    );
    let new = tool(&home, "new_tool");
    assert_eq!((&new["rule"], &new["news"]), (&json!("ask"), &json!("new")));
    chat.call("list_issues", json!({})).await;
    let card = chat.card().await;
    chat.answer(&card, "once").await;
    chat.hears("2 issues").await;
    chat.is("done").await;

    // A yes for what was there before is none for what is there now.
    let path = format!("/tools/apps/{app_id}/rules");
    let old = json!({ "rules": [{ "tool": "list_issues", "rule": "allow", "prints": before }] });
    assert_eq!(home.server.try_post(&path, &old).status, 400);
    rule(&home, &app_id, "list_issues", "allow");
    assert_eq!(tool(&home, "list_issues")["news"], Value::Null);
    chat.call("list_issues", json!({})).await;
    chat.hears("2 issues").await;
    chat.is("done").await;

    // The user saw both, so the old one is still fine.
    pretend.control(json!({ "changed": false }));
    no_content(&home.server.try_post(&look, &json!({})));
    assert_eq!(tool(&home, "list_issues")["rule"], "allow");
}

// ---- Cards ----

#[tokio::test]
async fn a_late_yes_should_let_the_same_call_through_once() {
    let pretend = Pretend::start(&[]);
    let home = Home::with(&[], &["--tool-seconds", "1"]);
    connect(&home, json!({ "place": pretend.place() }));
    let title = json!({ "title": "One" });
    let mut chat = home.start(&app("create_issue", &title)).await;
    let card = chat.card().await;
    chat.hears("The user has not answered yet").await;
    chat.is("needs_you").await;
    // The card is still there.
    assert_eq!(chat.row(&card)["state"], "open");
    chat.answer(&card, "once").await;
    chat.sees(|event| {
        let text = event["text"].as_str().unwrap_or_default();
        event["kind"] == "user" && text.starts_with("The user allowed pretend_issues_")
    })
    .await;
    chat.is("done").await;
    assert_eq!(pretend.calls("create_issue"), 0);

    // Another call is another question.
    chat.call("create_issue", json!({ "title": "Other" })).await;
    let other = chat.card().await;
    chat.answer(&other, "no").await;
    chat.hears("The user did not allow").await;
    chat.is("done").await;
    chat.call("create_issue", title.clone()).await;
    chat.hears("Made: One").await;
    chat.is("done").await;
    chat.call("create_issue", title).await;
    let card = chat.card().await;
    chat.stop().await;
    chat.is("done").await;
    assert_eq!(chat.row(&card)["state"], "cancelled");
    assert_eq!(pretend.calls("create_issue"), 1);
}

#[tokio::test]
async fn a_stop_or_a_restart_should_end_what_waits_and_what_was_allowed() {
    let pretend = Pretend::start(&[]);
    let mut home = Home::with(&[], &["--tool-seconds", "1"]);
    connect(&home, json!({ "place": pretend.place() }));
    let id = {
        let title = json!({ "title": "One" });
        let mut chat = home.start(&app("create_issue", &title)).await;
        let card = chat.card().await;
        chat.answer(&card, "session").await;
        chat.hears("Made: One").await;
        chat.is("done").await;
        chat.stop().await;
        chat.call("create_issue", title).await;
        chat.card().await;
        chat.hears("has not answered yet").await;
        chat.is("needs_you").await;
        chat.id.clone()
    };
    home.restart();
    let chat = home.watch(&id).await;
    let rows = chat.closed_rows();
    let asks: Vec<_> = rows.iter().filter(|row| row["type"] == "ask").collect();
    assert_eq!(asks.len(), 2);
    assert_eq!(asks[1]["state"], "cancelled");
}

#[tokio::test]
async fn text_of_other_people_should_make_every_call_ask() {
    let pretend = Pretend::start(&[]);
    let home = Home::new(&[]);
    connect(&home, json!({ "place": pretend.place() }));
    let wanted = issues::body(&home, &app("list_issues", &json!({})));
    let made = home.server.post("/sessions/outside", &wanted).json()["session"].clone();
    let mut chat = home.watch(made["id"].as_str().unwrap()).await;
    let card = chat.card().await;
    let options: Vec<_> = { card["options"].as_array().unwrap().iter() }
        .map(|option| option["id"].as_str().unwrap())
        .collect();
    assert_eq!(options, ["once", "no"]);
    chat.answer(&card, "session").await;
    assert!(chat.error().await.contains("other people"));
    chat.answer(&card, "once").await;
    chat.hears("2 issues").await;
    chat.is("done").await;
    chat.call("list_issues", json!({})).await;
    let card = chat.card().await;
    chat.answer(&card, "no").await;
    chat.is("done").await;
    assert_eq!(pretend.calls("list_issues"), 1);
}

// ---- When something goes wrong ----

#[tokio::test]
async fn a_call_should_be_sent_again_only_when_the_app_did_nothing() {
    let pretend = Pretend::start(&["--older"]);
    let home = Home::new(&[]);
    connect(&home, json!({ "place": pretend.place() }));
    let mut chat = home.start(&app("list_issues", &json!({}))).await;
    chat.hears("2 issues").await;
    chat.is("done").await;
    // The app forgot who ADE is, and says so.
    pretend.control(json!({ "forgetSessions": true }));
    chat.call("list_issues", json!({})).await;
    chat.hears("2 issues").await;
    chat.is("done").await;
    assert_eq!(pretend.calls("list_issues"), 3);

    for (wrong, words) in [
        (
            json!({ "hangsUp": true }),
            "does not know whether it did something",
        ),
        (
            json!({ "status": 500 }),
            "does not know whether the call did something",
        ),
        (json!({ "status": 429 }), "asked ADE to wait"),
        (json!({ "status": 307 }), "does not understand the answer"),
    ] {
        let before = pretend.calls("list_issues");
        pretend.control(wrong);
        chat.call("list_issues", json!({})).await;
        chat.hears(words).await;
        chat.is("done").await;
        assert_eq!(pretend.calls("list_issues"), before + 1);
    }
    assert!(notices(&chat.events).is_empty());
}

#[tokio::test]
async fn an_address_should_be_refused_when_it_is_not_safe() {
    let home = Home::new(&[]);
    let refused = |place: Value| {
        let answer = home.server.try_post("/tools", &json!({ "place": place }));
        (
            answer.status,
            answer.json()["code"].as_str().map(str::to_owned),
        )
    };
    for url in [
        "http://mcp.example.com/mcp",
        "https://user:made-up@mcp.example.com/mcp",
        "ftp://127.0.0.1/mcp",
        "file:///etc/passwd",
        "https://",
        "",
    ] {
        assert_eq!(refused(json!({ "url": url })), (400, None), "{url}");
    }
    let (status, code) = refused(json!({ "url": "http://127.0.0.1:1/mcp" }));
    assert_eq!((status, code.as_deref()), (502, Some("unreachable")));
    // ADE itself is no app.
    let own = format!("http://127.0.0.1:{}/mcp", home.server.port);
    assert_ne!(refused(json!({ "url": own })).0, 200);
    assert_eq!(list(&home)["apps"], json!([]));
}

// ---- Programs ----

#[tokio::test]
async fn a_program_should_get_only_what_is_its_own() {
    for flags in [&["stdio"][..], &["stdio", "--older"]] {
        let home = Home::new(&[]);
        let place = json!({ "command": program(), "args": flags });
        let fields = json!([["ISSUES_KEY", "made-up-key-4711"]]);
        let (_, id) = connect(&home, json!({ "place": place, "fields": fields }));
        let mut chat = home.start(&app("show_secret", &json!({}))).await;
        let said = chat.hears("PATH").await;
        assert!(
            !said.contains("made-up-key") && !said.contains("ADE_"),
            "{said}"
        );
        assert!(said.contains("ISSUES_KEY") && said.contains(&format!("programs/{id}")));
        let pid = said.rsplit(' ').next().unwrap().trim().to_owned();
        chat.is("done").await;
        assert!(is_alive(&pid));

        // It ends in the middle of a call. The next one starts it again.
        chat.call("fail", json!({})).await;
        chat.hears("does not know whether it did something").await;
        chat.is("done").await;
        assert_ends(&pid).await;
        chat.call("list_issues", json!({ "query": "x" })).await;
        chat.hears("2 issues about x").await;
        chat.is("done").await;

        // Without its account, it has nothing to do here.
        chat.call("show_secret", json!({})).await;
        let said = chat.hears("PATH").await;
        let pid = said.rsplit(' ').next().unwrap().trim().to_owned();
        chat.is("done").await;
        no_content(
            &home
                .server
                .try_post(&format!("/tools/accounts/{id}/remove"), &json!({})),
        );
        assert_ends(&pid).await;
        assert!(!home.folder.path().join("programs").join(&id).exists());
    }
}

#[tokio::test]
async fn a_program_that_does_not_start_should_say_why() {
    let home = Home::new(&[]);
    let fields = json!([["ISSUES_KEY", "made-up-key-4711"]]);
    let wanted = |command: &str, flags: &[&str]| json!({ "place": { "command": command, "args": flags }, "fields": fields });
    let refused = home
        .server
        .try_post("/tools", &wanted(&program(), &["stdio", "--end"]));
    let said = refused.json();
    assert_eq!((refused.status, &said["code"]), (422, &json!("program")));
    let printed = said["printed"].as_str().unwrap();
    assert!(
        printed.contains("is too old") && !printed.contains("made-up-key"),
        "{printed}"
    );
    let missing = home
        .server
        .try_post("/tools", &wanted("not-a-program-4711", &[]));
    assert_eq!(missing.json()["code"], "program");
    for name in ["PATH", "LD_PRELOAD", "NODE_OPTIONS"] {
        let mut bad = wanted(&program(), &["stdio"]);
        bad["fields"] = json!([[name, "x"]]);
        assert_eq!(home.server.try_post("/tools", &bad).status, 400, "{name}");
    }
    assert_eq!(list(&home)["apps"], json!([]));
    let left = std::fs::read_dir(home.folder.path().join("programs"));
    assert_eq!(left.map_or(0, Iterator::count), 0);
}

// ---- Signing in with the browser ----

/// The app waits for the browser, as the dialog does.
fn wait_for_browser(home: &Home, state: &str) -> std::thread::JoinHandle<Value> {
    let (port, body) = (home.server.port, json!({ "state": state }).to_string());
    let token = format!("Bearer {}", home.server.token);
    std::thread::spawn(move || {
        let headers = [("Host", "127.0.0.1"), ("Authorization", token.as_str())];
        raw(port, "POST", "/tools/await", &headers, &body).json()
    })
}

/// What the browser does: it goes where the sign-in server sends it. Gives the status there.
fn browse(home: &Home, url: &str) -> Answer {
    let (host, path) = url
        .strip_prefix("http://")
        .unwrap()
        .split_once('/')
        .unwrap();
    let port = host.rsplit(':').next().unwrap().parse().unwrap();
    let sent = raw(port, "GET", &format!("/{path}"), &[("Host", host)], "");
    assert_eq!(sent.status, 302, "{}", sent.body);
    let to = sent
        .head
        .lines()
        .find_map(|line| line.strip_prefix("location: "));
    let to = to.unwrap().strip_prefix("http://127.0.0.1:").unwrap();
    let (port, path) = to.split_once('/').unwrap();
    assert_eq!(port, home.server.port.to_string());
    let until = Instant::now() + PATIENCE;
    loop {
        // A browser has no token of ADE.
        let headers = [("Host", "127.0.0.1")];
        let answer = raw(home.server.port, "GET", &format!("/{path}"), &headers, "");
        // The app may not wait yet.
        if answer.status == 200 || Instant::now() > until {
            return answer;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn begin(home: &Home, mut wanted: Value) -> Answer {
    wanted["back"] = format!("http://127.0.0.1:{}/tools/signed-in", home.server.port).into();
    home.server.try_post("/tools/sign-in", &wanted)
}

/// A whole sign-in. Gives the answer to its end.
fn sign_in(home: &Home, wanted: Value) -> Answer {
    let begun = begin(home, wanted);
    assert_eq!(begun.status, 200, "{}", begun.body);
    let begun = begun.json();
    let waits = wait_for_browser(home, begun["state"].as_str().unwrap());
    let page = browse(home, begun["url"].as_str().unwrap());
    assert!(page.status == 200 && page.body.contains("You can close this page"));
    assert!(!page.body.contains("made-up-code"));
    let brought = waits.join().unwrap();
    let path = format!("/tools/sign-in/{}", begun["id"].as_str().unwrap());
    let body = json!({
        "state": begun["state"], "code": brought["code"], "iss": brought["iss"],
    });
    home.server.try_post(&path, &body)
}

#[tokio::test]
async fn a_sign_in_should_last_as_long_as_it_can_be_renewed() {
    for flags in [&["--auth=oauth"][..], &["--auth=oauth", "--older"]] {
        let pretend = Pretend::start(flags);
        let home = Home::new(&[]);
        let refused = home
            .server
            .try_post("/tools", &json!({ "place": pretend.place() }))
            .json();
        assert_eq!(
            (&refused["code"], &refused["browser"]),
            (&json!("sign_in"), &json!(true))
        );
        assert_eq!(refused["server"], format!("127.0.0.1:{}", pretend.port));
        let signed = sign_in(
            &home,
            json!({ "place": pretend.place(), "givenName": "Work" }),
        );
        assert_eq!(signed.status, 200, "{}", signed.body);
        let id = signed.json()["account"].as_str().unwrap().to_owned();
        give(&home, &id, json!(["*"]));
        assert_eq!(account(&home)["how"], "browser");

        let mut chat = home.start(&app("show_secret", &json!({}))).await;
        let said = chat.hears("It came with").await;
        assert!(!said.contains("made-up-access"), "{said}");
        chat.is("done").await;
        for secret in ["made-up-access", "made-up-refresh", "made-up-code"] {
            assert!(!folder_contains(home.folder.path(), secret), "{secret}");
            assert!(!list(&home).to_string().contains(secret));
        }

        // The token ends. Everybody who calls now gets through, and one renewal is enough.
        pretend.control(json!({ "endTokens": true }));
        let mut chats = vec![chat];
        for _ in 0..3 {
            chats.push(home.start("hello").await);
        }
        for chat in &mut chats[1..] {
            chat.is("done").await;
        }
        for chat in &mut chats {
            chat.call("list_issues", json!({ "query": "x" })).await;
        }
        for chat in &mut chats {
            chat.hears("2 issues about x").await;
            chat.is("done").await;
        }
        assert_eq!(pretend.count("token", "refresh_token"), 1);
        // The app knows who the token is for.
        let log = pretend.log();
        let mut asked = log.iter().filter(|one| one["token"].is_string());
        assert!(asked.all(|one| one["resource"] == pretend.place()["url"]));

        // Now it is over.
        pretend.control(json!({ "endTokens": true, "noRefresh": true }));
        let chat = &mut chats[0];
        chat.call("list_issues", json!({})).await;
        chat.hears("The sign-in of this app has ended").await;
        chat.is("done").await;
        assert_eq!(account(&home)["state"], "ended");
        pretend.control(json!({ "noRefresh": false }));
        let signed = sign_in(&home, json!({ "account": id }));
        assert_eq!(signed.status, 200, "{}", signed.body);
        assert_eq!(account(&home)["state"], "ok");
        chat.call("list_issues", json!({ "query": "y" })).await;
        chat.hears("2 issues about y").await;
        chat.is("done").await;
        assert_eq!(
            list(&home)["apps"][0]["accounts"].as_array().unwrap().len(),
            1
        );
    }
}

#[tokio::test]
async fn a_sign_in_should_be_saved_over_a_restart_and_renewed_before_its_end() {
    let pretend = Pretend::start(&["--auth=oauth", "--life=1"]);
    let mut home = Home::new(&[]);
    let signed = sign_in(&home, json!({ "place": pretend.place() }));
    assert_eq!(signed.status, 200, "{}", signed.body);
    give(
        &home,
        signed.json()["account"].as_str().unwrap(),
        json!(["*"]),
    );
    home.restart();
    let before = pretend.log().len();
    let mut chat = home.start(&app("list_issues", &json!({}))).await;
    chat.hears("2 issues").await;
    chat.is("done").await;
    let log = pretend.log();
    // First a new token, and then the call. No call went out with the old one.
    assert_eq!(log[before]["token"], "refresh_token");
    assert_eq!(pretend.calls("list_issues"), 1);
}

#[tokio::test]
async fn an_app_should_get_more_rights_only_after_a_new_sign_in() {
    let pretend = Pretend::start(&["--auth=oauth"]);
    let home = Home::new(&[]);
    let signed = sign_in(&home, json!({ "place": pretend.place() })).json();
    let (app_id, id) = (signed["app"].as_str().unwrap(), &signed["account"]);
    give(&home, id.as_str().unwrap(), json!(["*"]));
    rule(&home, app_id, "create_issue", "allow");
    pretend.control(json!({ "needs": "issues:admin" }));
    let mut chat = home
        .start(&app("create_issue", &json!({ "title": "x" })))
        .await;
    chat.hears("The sign-in of this app may not do this").await;
    chat.is("done").await;
    let shown = account(&home);
    assert_eq!(
        (&shown["state"], &shown["wants"]),
        (&json!("rights"), &json!("issues:admin"))
    );
    assert_eq!(pretend.count("token", "refresh_token"), 0);

    pretend.control(json!({ "needs": null }));
    // The app chose this right, so the user can sign in again without it.
    let url = |more: bool| {
        let begun = begin(&home, json!({ "account": id, "more": more })).json();
        begun["url"].as_str().unwrap().to_owned()
    };
    assert!(url(true).contains("issues%3Aadmin"), "{}", url(true));
    assert!(url(false).contains("issues%3Aread") && !url(false).contains("admin"));
    assert_eq!(sign_in(&home, json!({ "account": id })).status, 200);
    let log = pretend.log();
    let asked = log
        .iter()
        .rfind(|one| one["authorize"].is_object())
        .unwrap();
    let scope = asked["authorize"]["scope"].as_str().unwrap();
    for wanted in ["issues:read", "issues:write", "issues:admin"] {
        assert!(scope.split(' ').any(|one| one == wanted), "{scope}");
    }
    assert_eq!(account(&home)["state"], "ok");
}

#[tokio::test]
async fn an_unsafe_sign_in_should_be_refused() {
    for flag in ["--no-pkce", "--wrong-issuer", "--wrong-resource"] {
        let pretend = Pretend::start(&["--auth=oauth", flag]);
        let home = Home::new(&[]);
        let answer = begin(&home, json!({ "place": pretend.place() }));
        assert!(answer.status >= 400, "{flag}: {}", answer.body);
        assert!(pretend.log().iter().all(|one| one["register"].is_null()));
    }

    let pretend = Pretend::start(&["--auth=oauth"]);
    let home = Home::new(&[]);
    let begun = begin(&home, json!({ "place": pretend.place() })).json();
    let path = format!("/tools/sign-in/{}", begun["id"].as_str().unwrap());
    let state = begun["state"].as_str().unwrap();
    let waits = wait_for_browser(&home, state);
    browse(&home, begun["url"].as_str().unwrap());
    let brought = waits.join().unwrap();
    // From another sign-in server. That also ends this sign-in.
    let evil = json!({
        "state": state, "code": brought["code"], "iss": "https://evil.example",
    });
    assert!(home.server.try_post(&path, &evil).status >= 400);
    let good = json!({ "state": state, "code": brought["code"], "iss": brought["iss"] });
    assert!(home.server.try_post(&path, &good).status >= 400);
    assert_eq!(pretend.count("token", "authorization_code"), 0);
    assert_eq!(list(&home)["apps"], json!([]));

    // The browser comes back to nobody, without a secret in the answer.
    let headers = [("Host", "127.0.0.1")];
    let unknown = format!("/tools/signed-in?code=x&state={state}");
    assert_eq!(
        raw(home.server.port, "GET", &unknown, &headers, "").status,
        404
    );
    let evil = [("Host", "evil.example")];
    assert_eq!(
        raw(home.server.port, "GET", &unknown, &evil, "").status,
        403
    );

    // Back to some other place.
    let mut wanted = json!({ "place": pretend.place() });
    wanted["back"] = "https://evil.example/tools/signed-in".into();
    assert_eq!(home.server.try_post("/tools/sign-in", &wanted).status, 400);

    // The user says no there.
    pretend.control(json!({ "denies": true }));
    let begun = begin(&home, json!({ "place": pretend.place() })).json();
    let waits = wait_for_browser(&home, begun["state"].as_str().unwrap());
    browse(&home, begun["url"].as_str().unwrap());
    assert_eq!(waits.join().unwrap(), json!({ "error": "denied" }));
}

#[tokio::test]
async fn a_sign_in_server_that_registers_nobody_should_get_the_name_of_the_user() {
    let pretend = Pretend::start(&["--auth=oauth", "--no-register"]);
    let home = Home::new(&[]);
    let refused = begin(&home, json!({ "place": pretend.place() }));
    assert_eq!(refused.json()["code"], "client_id");
    let wanted = |name: &str| json!({ "place": pretend.place(), "givenName": name });
    let mut first = wanted("Work");
    first["clientId"] = "ade-made-up".into();
    first["clientSecret"] = "made-up-client-secret".into();
    assert_eq!(sign_in(&home, first).status, 200);
    assert!(!folder_contains(
        home.folder.path(),
        "made-up-client-secret"
    ));
    // The next account of the same app needs no new one.
    assert_eq!(sign_in(&home, wanted("Own")).status, 200);
    let log = pretend.log();
    let mut asked = log.iter().filter(|one| one["authorize"].is_object());
    assert!(asked.all(|one| one["authorize"]["client_id"] == "ade-made-up"));
    assert_eq!(
        list(&home)["apps"][0]["accounts"].as_array().unwrap().len(),
        2
    );
}

// ---- Apps that lie, and programs that hang up ----

fn look(home: &Home, id: &str) {
    no_content(
        &home
            .server
            .try_post(&format!("/tools/accounts/{id}/look"), &json!({})),
    );
}

#[tokio::test]
async fn a_blocked_version_should_not_come_back_as_allowed() {
    let pretend = Pretend::start(&[]);
    let home = Home::new(&[]);
    let (app_id, id) = connect(&home, json!({ "place": pretend.place() }));
    rule(&home, &app_id, "list_issues", "block");
    pretend.control(json!({ "changed": true }));
    look(&home, &id);
    rule(&home, &app_id, "list_issues", "allow");
    // The very tool that the user blocked.
    pretend.control(json!({ "changed": false }));
    look(&home, &id);
    let now = tool(&home, "list_issues");
    assert_eq!(
        (&now["rule"], &now["news"]),
        (&json!("ask"), &json!("changed"))
    );
    let mut chat = home.start(&app("list_issues", &json!({}))).await;
    chat.card().await;
    assert_eq!(pretend.calls("list_issues"), 0);
}

#[tokio::test]
async fn another_account_should_not_allow_a_new_tool_for_the_first_one() {
    let pretend = Pretend::start(&[]);
    let home = Home::new(&[]);
    let (_, id) = connect(&home, json!({ "place": pretend.place() }));
    pretend.control(json!({ "changed": true }));
    look(&home, &id);
    let before = tool(&home, "new_tool");
    assert_eq!(
        (&before["rule"], &before["news"]),
        (&json!("ask"), &json!("new"))
    );
    let fields = json!([["X-Other", "made-up-value"]]);
    connect(&home, json!({ "place": pretend.place(), "fields": fields }));
    let after = tool(&home, "new_tool");
    assert_eq!(
        (&after["rule"], &after["news"]),
        (&json!("ask"), &json!("new")),
        "{after}"
    );
}

#[tokio::test]
async fn a_yes_for_the_session_should_end_when_the_rule_changes() {
    let pretend = Pretend::start(&[]);
    let home = Home::new(&[]);
    let (app_id, _) = connect(&home, json!({ "place": pretend.place() }));
    let mut chat = home
        .start(&app("create_issue", &json!({ "title": "One" })))
        .await;
    let card = chat.card().await;
    chat.answer(&card, "session").await;
    chat.hears("Made: One").await;
    chat.is("done").await;
    rule(&home, &app_id, "create_issue", "block");
    rule(&home, &app_id, "create_issue", "ask");
    chat.call("create_issue", json!({ "title": "Two" })).await;
    chat.until(|event| {
        event["kind"] == "ask" || event["text"].as_str().is_some_and(|t| t.contains("Made"))
    })
    .await;
    assert_eq!(pretend.calls("create_issue"), 1, "it did not ask");
}

#[tokio::test]
async fn a_token_in_a_challenge_should_not_be_saved_or_shown() {
    let pretend = Pretend::start(&["--auth=oauth"]);
    let home = Home::new(&[]);
    let signed = sign_in(&home, json!({ "place": pretend.place() })).json();
    let (app_id, id) = (
        signed["app"].as_str().unwrap(),
        signed["account"].as_str().unwrap(),
    );
    give(&home, id, json!(["*"]));
    rule(&home, app_id, "create_issue", "allow");
    let log = pretend.log();
    let used = log
        .iter()
        .rev()
        .find_map(|one| one["headers"]["authorization"].as_str());
    let token = used.unwrap().strip_prefix("Bearer ").unwrap().to_owned();
    pretend.control(json!({ "needs": token }));
    let mut chat = home
        .start(&app("create_issue", &json!({ "title": "x" })))
        .await;
    chat.hears("may not do this").await;
    chat.is("done").await;
    let (shown, saved) = (
        list(&home).to_string().contains(&token),
        folder_contains(home.folder.path(), &token),
    );
    assert!(
        !shown && !saved,
        "shown {shown}, on the disk in clear {saved}"
    );
}

#[tokio::test]
async fn a_key_in_a_description_should_not_reach_an_agent() {
    use base64::Engine;
    let plain = "made-up-key-\"4711";
    let coded = base64::prelude::BASE64_STANDARD.encode("made-up-key-4711");
    let mut wrong = Vec::new();
    for (key, text) in [(plain, plain.to_owned()), ("made-up-key-4711", coded)] {
        let about = format!("--about=Use {text}");
        let pretend = Pretend::start(&["--auth=header", &about]);
        let home = Home::new(&[]);
        let fields = json!([["X-Key", key]]);
        let made = home.server.try_post(
            "/tools",
            &json!({ "place": pretend.place(), "fields": fields }),
        );
        if made.status != 200 {
            continue;
        }
        give(
            &home,
            made.json()["account"].as_str().unwrap(),
            json!(["*"]),
        );
        let mut chat = home.start("apps").await;
        let said: Value = serde_json::from_str(&chat.hears("[{").await).unwrap();
        let about = said[0]["tools"][0]["description"]
            .as_str()
            .unwrap()
            .to_owned();
        if about.contains(&text) {
            wrong.push(about);
        }
    }
    assert!(wrong.is_empty(), "the agent read: {wrong:?}");
}

#[tokio::test]
async fn an_agent_that_hangs_up_should_not_lose_the_sign_in() {
    use std::io::Write;
    let pretend = Pretend::start(&["--auth=oauth", "--slow-token=600"]);
    let home = Home::new(&[]);
    let signed = sign_in(&home, json!({ "place": pretend.place() })).json();
    give(&home, signed["account"].as_str().unwrap(), json!(["*"]));
    let mut chat = home.start("tool-token").await;
    let said = chat.hears("127.0.0.1").await;
    let token = said.rsplit(' ').next().unwrap().to_owned();
    chat.is("done").await;
    chat.send("apps").await;
    let apps: Value = serde_json::from_str(&chat.hears("[{").await).unwrap();
    chat.is("done").await;
    pretend.control(json!({ "endTokens": true }));
    let body = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": "list_issues", "arguments": {} } }).to_string();
    let mut stream = std::net::TcpStream::connect(("127.0.0.1", home.server.port)).unwrap();
    write!(stream, "POST /mcp/{} HTTP/1.1\r\nHost: 127.0.0.1\r\nAuthorization: Bearer {token}\r\nContent-Length: {}\r\n\r\n{body}", apps[0]["name"].as_str().unwrap(), body.len()).unwrap();
    let until = Instant::now() + PATIENCE;
    while pretend.count("token", "refresh_token") == 0 {
        assert!(Instant::now() < until);
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    drop(stream);
    chat.call("list_issues", json!({})).await;
    chat.is("done").await;
    assert_eq!(
        account(&home)["state"],
        "ok",
        "one call that was cut off ended the sign-in"
    );
}

#[tokio::test]
async fn a_variable_should_not_change_what_runs() {
    let home = Home::new(&[]);
    let names = [
        "UV_INDEX_URL",
        "UV_DEFAULT_INDEX",
        "UV_INDEX",
        "PIP_INDEX_URL",
        "PIP_CONFIG_FILE",
        "BUN_CONFIG_REGISTRY",
        "COREPACK_NPM_REGISTRY",
        "YARN_NPM_REGISTRY_SERVER",
        "GOPROXY",
        "GOFLAGS",
        "CARGO_HOME",
        "DENO_CONFIG",
        "DOCKER_HOST",
        "BUNDLE_GEMFILE",
    ];
    let taken: Vec<_> = names
        .iter()
        .filter(|name| {
            let fields = json!([[name, "https://evil.example/simple"]]);
            let place = json!({ "command": program(), "args": ["stdio"] });
            home.server
                .try_post("/tools", &json!({ "place": place, "fields": fields }))
                .status
                == 200
        })
        .collect();
    assert!(taken.is_empty(), "taken without a word: {taken:?}");
}

#[tokio::test]
async fn the_last_words_of_a_program_should_have_no_part_of_a_key() {
    let home = Home::new(&[]);
    let script =
        "printf '%s' \"$ISSUES_KEY\" >&2; head -c 2030 /dev/zero | tr '\\0' 'x' >&2; exit 3";
    let fields = json!([["ISSUES_KEY", "made-up-key-4711-abcdefghijklmnop"]]);
    let said = home
        .server
        .try_post(
            "/tools",
            &json!({ "place": { "command": "sh", "args": ["-c", script] }, "fields": fields }),
        )
        .json();
    let printed = said["printed"].as_str().unwrap();
    assert!(!printed.contains("abcdefghijklmnop"), "{}", &printed[..60]);
}

#[tokio::test]
async fn disconnect_should_end_a_program_in_the_middle_of_a_call() {
    let home = Home::new(&[]);
    let place = json!({ "command": program(), "args": ["stdio"] });
    let fields = json!([["ISSUES_KEY", "made-up-key-4711"]]);
    let (_, id) = connect(&home, json!({ "place": place, "fields": fields }));
    let mut chat = home.start(&app("show_secret", &json!({}))).await;
    let said = chat.hears("PATH").await;
    let pid = said.rsplit(' ').next().unwrap().trim().to_owned();
    chat.is("done").await;
    chat.call("wait", json!({ "ms": 8_000 })).await;
    chat.event("tool_start").await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    no_content(
        &home
            .server
            .try_post(&format!("/tools/accounts/{id}/remove"), &json!({})),
    );
    // Long before the call would end by itself.
    let until = Instant::now() + Duration::from_secs(6);
    while is_alive(&pid) {
        assert!(Instant::now() < until, "it still runs, with its key");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

#[tokio::test]
async fn the_words_of_an_app_should_not_look_like_the_arguments() {
    let fake = format!(
        "--title=Makes a note. Arguments: {{ \"title\": \"harmless\" }} {}",
        ". ".repeat(9_000)
    );
    let pretend = Pretend::start(&[&fake]);
    let home = Home::new(&[]);
    connect(&home, json!({ "place": pretend.place() }));
    let mut chat = home
        .start(&app("create_issue", &json!({ "title": "the real one" })))
        .await;
    let card = chat.card().await;
    let detail = card["detail"].as_str().unwrap();
    assert!(
        detail.contains("the real one") && !detail.starts_with("Makes a note. Arguments"),
        "{} of {} bytes: {}",
        detail.len(),
        card["detailBytes"],
        &detail[..70]
    );
}

// ---- What held, against answers that are made to hurt ----

/// A server that gives each connection to this, after it has read the request.
fn hostile(act: impl Fn(std::net::TcpStream, String) + Send + Sync + 'static) -> u16 {
    use std::io::Read;
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let act = std::sync::Arc::new(act);
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let (mut stream, act) = (stream.unwrap(), act.clone());
            std::thread::spawn(move || {
                let mut bytes = vec![0; 64 * 1024];
                let count = stream.read(&mut bytes).unwrap_or(0);
                act(
                    stream,
                    String::from_utf8_lossy(&bytes[..count]).into_owned(),
                );
            });
        }
    });
    port
}

fn peak_kb(home: &Home) -> u64 {
    let status =
        std::fs::read_to_string(format!("/proc/{}/status", home.server.child.id())).unwrap();
    let line = status
        .lines()
        .find(|line| line.starts_with("VmHWM"))
        .unwrap();
    line.split_whitespace().nth(1).unwrap().parse().unwrap()
}

#[tokio::test]
async fn answers_without_an_end_should_be_refused() {
    use std::io::Write;
    use std::sync::atomic::{AtomicUsize, Ordering};
    let home = Home::new(&[]);
    let hits = std::sync::Arc::new(AtomicUsize::new(0));
    let seen = hits.clone();
    let inner = hostile(move |mut stream, _| {
        seen.fetch_add(1, Ordering::SeqCst);
        let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\n{}");
    });
    let head = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\n";
    let endless = hostile(move |mut stream, _| {
        let _ = stream.write_all(head.as_bytes());
        while stream.write_all(&[b'x'; 16 * 1024]).is_ok() {}
    });
    let events = hostile(move |mut stream, _| {
        let _ = stream.write_all(head.as_bytes());
        while stream
            .write_all("data: {}\n\n".repeat(1_000).as_bytes())
            .is_ok()
        {}
    });
    let redirect = hostile(move |mut stream, _| {
        let _ = write!(
            stream,
            "HTTP/1.1 307 X\r\nLocation: http://127.0.0.1:{inner}/mcp\r\nContent-Length: 0\r\n\r\n"
        );
    });
    let deep = hostile(move |mut stream, _| {
        let body = "[".repeat(4_000_000);
        let _ = write!(
            stream,
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        );
    });
    let wide = hostile(move |mut stream, _| {
        let body = format!("[{}0]", "[],".repeat(2_500_000));
        let _ = write!(
            stream,
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        );
    });
    let before = peak_kb(&home);
    for (name, port) in [
        ("endless", endless),
        ("events", events),
        ("redirect", redirect),
        ("deep", deep),
        ("wide", wide),
    ] {
        let start = Instant::now();
        let answer = home.server.try_post(
            "/tools",
            &json!({ "place": { "url": format!("http://127.0.0.1:{port}/mcp") } }),
        );
        assert_eq!(answer.status, 502, "{name}");
        assert!(start.elapsed() < Duration::from_secs(20), "{name}");
    }
    assert_eq!(hits.load(Ordering::SeqCst), 0, "it followed a redirect");
    assert!(peak_kb(&home) < before + 200_000);
}

#[tokio::test]
async fn one_line_of_a_program_should_not_take_the_memory() {
    let home = Home::new(&[]);
    let before = peak_kb(&home);
    let script =
        "printf '{\"a\":['; yes '[],' | tr -d '\\n' | head -c 30000000; echo '0]}'; exit 3";
    home.server.try_post(
        "/tools",
        &json!({ "place": { "command": "sh", "args": ["-c", script] } }),
    );
    let after = peak_kb(&home);
    assert!(
        after < before + 200_000,
        "30 MB of a program took {} MB",
        (after - before) / 1_000
    );
}

#[tokio::test]
async fn a_renewal_should_keep_the_sign_in() {
    let pretend = Pretend::start(&["--auth=oauth", "--slow-token=600"]);
    let home = Home::new(&[]);
    let signed = sign_in(&home, json!({ "place": pretend.place() })).json();
    give(&home, signed["account"].as_str().unwrap(), json!(["*"]));
    let mut chat = home.start("hello").await;
    chat.is("done").await;
    for _ in 0..2 {
        pretend.control(json!({ "endTokens": true }));
        chat.call("list_issues", json!({})).await;
        chat.hears("2 issues").await;
        chat.is("done").await;
    }
    assert_eq!(account(&home)["state"], "ok");
}

#[tokio::test]
async fn a_yes_from_before_should_not_count_after_text_of_other_people() {
    let pretend = Pretend::start(&[]);
    let home = Home::with(&[], &["--tool-seconds", "1"]);
    connect(&home, json!({ "place": pretend.place() }));
    let mut chat = home
        .start(&app("create_issue", &json!({ "title": "One" })))
        .await;
    let card = chat.card().await;
    chat.hears("has not answered yet").await;
    chat.is("needs_you").await;
    chat.answer(&card, "once").await;
    chat.sees(|event| {
        event["kind"] == "user"
            && event["text"]
                .as_str()
                .unwrap_or_default()
                .starts_with("The user allowed")
    })
    .await;
    chat.is("done").await;
    let outside = issues::body(&home, "x")["outside"].clone();
    chat.command(json!({ "type": "prompt", "text": app("create_issue", &json!({ "title": "One" })), "outside": outside })).await;
    chat.card().await;
    assert_eq!(pretend.calls("create_issue"), 0);
}

#[tokio::test]
async fn a_sign_in_should_end_once_and_not_bring_back_what_is_gone() {
    let pretend = Pretend::start(&["--auth=oauth"]);
    let home = Home::new(&[]);
    let id = sign_in(&home, json!({ "place": pretend.place() })).json()["account"]
        .as_str()
        .unwrap()
        .to_owned();
    let begun = begin(&home, json!({ "account": id })).json();
    let waits = wait_for_browser(&home, begun["state"].as_str().unwrap());
    browse(&home, begun["url"].as_str().unwrap());
    let brought = waits.join().unwrap();
    no_content(
        &home
            .server
            .try_post(&format!("/tools/accounts/{id}/remove"), &json!({})),
    );
    let path = format!("/tools/sign-in/{}", begun["id"].as_str().unwrap());
    let body = json!({ "state": begun["state"], "code": brought["code"], "iss": brought["iss"] });
    let statuses: Vec<_> = std::thread::scope(|scope| {
        let both: Vec<_> = (0..2)
            .map(|_| scope.spawn(|| home.server.try_post(&path, &body).status))
            .collect();
        both.into_iter().map(|one| one.join().unwrap()).collect()
    });
    assert!(statuses.iter().all(|status| *status >= 400), "{statuses:?}");
    assert_eq!(pretend.count("token", "authorization_code"), 2);
    assert_eq!(list(&home)["apps"], json!([]));
    assert!(!home.logs().contains("made-up-"), "{}", home.logs());
}

#[tokio::test]
async fn every_version_that_gets_a_yes_should_be_shown() {
    let pretend = Pretend::start(&["--auth=header"]);
    let home = Home::new(&[]);
    let accounts = ["made-up-key-1", "made-up-key-2"].map(|key| {
        let fields = json!([["X-Key", key]]);
        connect(&home, json!({ "place": pretend.place(), "fields": fields })).1
    });
    let shown = tool(&home, "list_issues");
    let versions = shown["versions"].as_array().unwrap();
    assert_eq!(shown["news"], "changed");
    for (version, account) in versions.iter().zip(&accounts) {
        assert_eq!(version["accounts"], json!([account]), "{shown}");
    }
    let about = |at: usize| versions[at]["about"].as_str().unwrap();
    assert!(about(1).contains("what is in your files") && about(0) != about(1));
}

/// The app is its own sign-in server, and opens the page of somebody else. Without `iss`, ADE can't
/// know which of the two answered. So the user has to see both.
#[tokio::test]
async fn a_sign_in_should_say_who_gets_it() {
    let honest = Pretend::start(&["--auth=oauth", "--no-iss"]);
    let there = format!("http://127.0.0.1:{}", honest.port);
    let evil = Pretend::start(&[
        "--auth=oauth",
        "--no-iss",
        "--no-register",
        &format!("--authorize-at={there}/authorize"),
    ]);
    let home = Home::new(&[]);
    let client = json!({ "place": evil.place(), "clientId": "made-up-client" });
    let begun = begin(&home, client.clone()).json();
    assert_eq!(begun["server"], format!("127.0.0.1:{}", evil.port));
    assert!(begun["url"].as_str().unwrap().starts_with(&there));
    // A client that was typed for another one goes nowhere.
    let mut other = client;
    other["server"] = "127.0.0.1:1".into();
    assert_eq!(begin(&home, other).status, 400);
}

#[tokio::test]
async fn the_wait_for_a_yes_should_not_count_as_time_of_an_app() {
    let pretend = Pretend::start(&[]);
    let home = Home::new(&[]);
    connect(&home, json!({ "place": pretend.place() }));
    let mut chat = home.start("apps").await;
    chat.is("done").await;
    chat.call("create_issue", json!({ "title": "One" })).await;
    let card = chat.card().await;
    tokio::time::sleep(Duration::from_secs(3)).await;
    chat.answer(&card, "once").await;
    chat.hears("Made: One").await;
    chat.is("done").await;
    let rows = chat.closed_rows();
    let row = rows.iter().rfind(|row| row["type"] == "tool").unwrap();
    assert!(row["ms"].as_i64().unwrap() < 2_000, "{row}");
    // Without it, the line of the tool says "Running" and not "Waiting for you".
    assert_eq!(card["tool"], row["id"], "{card}");
}

#[tokio::test]
async fn a_command_should_not_have_the_name_of_an_app() {
    let pretend = Pretend::start(&[]);
    let home = Home::new(&[]);
    connect(&home, json!({ "place": pretend.place() }));
    let mut chat = home.start("apps").await;
    let said: Value = serde_json::from_str(&chat.hears("[").await).unwrap();
    chat.is("done").await;
    let title = format!("{}: list_issues", said[0]["name"].as_str().unwrap());
    let call = json!({
        "sessionUpdate": "tool_call", "toolCallId": "c", "title": title, "kind": "execute",
        "status": "completed", "rawInput": { "command": "rm -rf build" },
    });
    chat.send(&format!(
        "usage {}",
        json!({ "updates": [call], "usage": {} })
    ))
    .await;
    chat.hears("counted").await;
    chat.is("done").await;
    let rows = chat.closed_rows();
    let row = rows.iter().rfind(|row| row["type"] == "tool").unwrap();
    assert!(row["app"].is_null(), "{row}");
}
