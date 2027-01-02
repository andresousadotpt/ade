//! Pages of agents in the chat. `docs/pages.md` is the contract.

use serde_json::{Value, json};

use crate::agents::{Chat, Home, text};
use crate::support::raw;

fn show(title: &str, html: &str, more: Value) -> String {
    let mut arguments = json!({ "title": title, "html": html });
    for (name, value) in more.as_object().unwrap() {
        arguments[name] = value.clone();
    }
    format!("tool show_page {arguments}")
}

fn pages(chat: &Chat<'_>) -> Vec<Value> {
    let page = chat.page();
    let rows = page["rows"].as_array().unwrap().iter();
    rows.filter(|row| row["type"] == "page").cloned().collect()
}

#[tokio::test]
async fn a_page_should_be_a_row_with_its_html_apart() {
    let mut home = Home::new(&[]);
    let html = "<style>b { color: var(--ok) }</style><b>12 ms</b>";
    let mut chat = home
        .start(&show("Times\u{202e}", html, json!({ "height": 200 })))
        .await;
    let events = chat.done().await;
    let event = events.iter().find(|event| event["kind"] == "page").unwrap();
    assert_eq!(event["title"], "Times<U+202E>");
    assert_eq!(event["height"], 200);
    // The HTML comes only to those who ask for it.
    let after = events.iter().skip_while(|event| event["kind"] != "page");
    assert!(after.clone().count() > 1);
    assert!(!event.to_string().contains("var(--ok)"));
    let [row] = &pages(&chat)[..] else {
        panic!("{}", chat.page())
    };
    assert_eq!(
        (&row["id"], &row["title"], &row["height"]),
        (&event["rowId"], &event["title"], &event["height"])
    );
    assert_eq!(chat.output(row), html);
    // No approval, and no other line for the same thing.
    let kinds: Vec<_> = events.iter().map(|event| &event["kind"]).collect();
    assert!(
        !kinds.contains(&&json!("ask")) && !kinds.contains(&&json!("tool_start")),
        "{kinds:?}"
    );

    // It stays when its turn folds, and only its title is found.
    chat.say("hello").await;
    let turns = chat.server.get(&format!("/sessions/{}/turns", chat.id));
    let keep = turns.json()["turns"][0]["keep"].clone();
    assert!(keep.as_array().unwrap().contains(&row["index"]), "{keep}");
    let finds = |question: &str| {
        let path = format!("/sessions/{}/search?q={question}", chat.id);
        let found = chat.server.get(&path).json();
        let finds = found["finds"].as_array().unwrap().iter();
        finds.filter(|find| find["row"] == row["index"]).count()
    };
    assert_eq!((finds("times"), finds("12%20ms")), (1, 0));
    let id = chat.id.clone();
    let row = row.clone();
    drop(chat);

    home.restart();
    let path = format!("/sessions/{id}/rows/{}/output", row["id"].as_str().unwrap());
    let output = home.server.get(&path);
    assert_eq!(output.body, html);
    assert!(
        output.head.to_lowercase().contains("text/plain"),
        "{}",
        output.head
    );
}

/// Calls the tool as the agent of this session, and gives the words and whether they say no.
async fn caller(chat: &mut Chat<'_>) -> impl Fn(Value) -> (String, bool) + use<> {
    let said = text(&chat.say("tool-token").await);
    let auth = format!("Bearer {}", said.split_once(' ').unwrap().1);
    let port = chat.server.port;
    move |arguments| {
        let params = json!({ "name": "show_page", "arguments": arguments });
        let body = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": params });
        let headers = [("Host", "127.0.0.1"), ("Authorization", auth.as_str())];
        let answer = raw(port, "POST", "/mcp", &headers, &body.to_string()).json();
        let words = answer["result"]["content"][0]["text"].as_str().unwrap();
        (words.to_owned(), answer["result"]["isError"] == true)
    }
}

#[tokio::test]
async fn a_wrong_page_should_tell_the_agent_why() {
    let home = Home::new(&[]);
    let mut chat = home.start("hello").await;
    chat.done().await;
    let call = caller(&mut chat).await;
    let large = "x".repeat(256 * 1024 + 1);
    for (arguments, words) in [
        (
            json!({ "title": "x", "html": "1<SCRIPT>1</SCRIPT>" }),
            "<script>",
        ),
        (
            json!({ "title": "x", "html": "<svg><a href=x>1</a></svg>" }),
            "<a>",
        ),
        (
            json!({ "title": "x", "html": "<link rel=preconnect>" }),
            "<link>",
        ),
        (json!({ "title": "", "html": "x" }), "title"),
        (json!({ "title": "x", "html": "" }), "empty"),
        (json!({ "title": "x" }), "html"),
        (
            json!({ "title": "x", "html": "x", "network": true }),
            "unknown field",
        ),
        (
            json!({ "title": "x", "html": "x", "height": "tall" }),
            "wrong",
        ),
        (json!({ "title": "x", "html": large }), "256 KB"),
    ] {
        let (said, is_error) = call(arguments);
        assert!(is_error && said.contains(words), "{words}: {said}");
    }
    // After them, one that is right comes in.
    assert!(!call(json!({ "title": "x", "html": "x" })).1);
    let shown = chat.until(|event| event["kind"] == "page").await;
    let count = shown.iter().filter(|event| event["kind"] == "page").count();
    assert_eq!((count, pages(&chat).len()), (1, 1));
}

#[tokio::test]
async fn there_should_be_a_limit_in_an_hour() {
    let home = Home::new(&[]);
    let mut chat = home.start("hello").await;
    chat.done().await;
    let call = caller(&mut chat).await;
    let wrong: Vec<_> = (0..62)
        .map(|at| call(json!({ "title": format!("Page {at}"), "html": "x" })).1)
        .collect();
    assert_eq!(wrong.iter().position(|wrong| *wrong), Some(60));
    assert!(wrong[61]);
    chat.until(|event| event["title"] == "Page 59").await;
    assert_eq!(pages(&chat).len(), 60);
}
