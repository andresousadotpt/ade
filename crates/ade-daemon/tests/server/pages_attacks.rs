//! Pages of agents that try more than they may. `docs/pages.md` is the contract.

use serde_json::{Value, json};

use crate::agents::{Chat, Home, text};
use crate::back::{row_of, went};
use crate::support::raw;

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

fn pages(chat: &Chat<'_>) -> Vec<Value> {
    let page = chat.page();
    let rows = page["rows"].as_array().unwrap().iter();
    rows.filter(|row| row["type"] == "page").cloned().collect()
}

/// "At most 60 in an hour for each session."
#[tokio::test]
async fn a_restart_should_not_give_sixty_more_pages() {
    let mut home = Home::new(&[]);
    let mut chat = home.start("hello").await;
    chat.done().await;
    let call = caller(&mut chat).await;
    for at in 0..60 {
        let (said, wrong) = call(json!({ "title": format!("Page {at}"), "html": "x" }));
        assert!(!wrong, "{said}");
    }
    assert!(call(json!({ "title": "One more", "html": "x" })).1);
    chat.until(|event| event["title"] == "Page 59").await;
    let id = chat.id.clone();
    drop(chat);

    home.restart();
    let mut chat = home.watch(&id).await;
    // All of the old events come first.
    chat.until(|event| event["title"] == "Page 59").await;
    let call = caller(&mut chat).await;
    let (said, wrong) = call(json!({ "title": "After the restart", "html": "x" }));
    assert!(wrong, "{said}");
}

/// The HTML goes with its row, and can't be asked for any more.
#[tokio::test]
async fn going_back_should_take_the_page_and_its_html() {
    let home = Home::new(&[]);
    let mut chat = home.start("hello").await;
    chat.done().await;
    chat.say("tool show_page {\"title\":\"Times\",\"html\":\"<b>private words</b>\"}")
        .await;
    let shown = pages(&chat);
    let path = format!(
        "/sessions/{}/rows/{}/output",
        chat.id,
        shown[0]["id"].as_str().unwrap()
    );
    assert_eq!(chat.server.get(&path).status, 200);
    let row = row_of(
        &chat,
        "tool show_page {\"title\":\"Times\",\"html\":\"<b>private words</b>\"}",
    );
    went(&chat, row, None);
    assert!(pages(&chat).is_empty());
    assert_eq!(chat.server.get(&path).status, 404);
}

/// A page is only in the session whose agent showed it, and its HTML is only there as well.
#[tokio::test]
async fn a_page_should_be_only_in_its_own_session() {
    let home = Home::new(&[]);
    let mut one = home.start("hello").await;
    one.done().await;
    let mut two = home.start("hello").await;
    two.done().await;
    let call = caller(&mut one).await;
    assert!(!call(json!({ "title": "Mine", "html": "<b>1</b>" })).1);
    one.until(|event| event["kind"] == "page").await;
    assert_eq!((pages(&one).len(), pages(&two).len()), (1, 0));
    let row = pages(&one)[0]["id"].as_str().unwrap().to_owned();
    let path = format!("/sessions/{}/rows/{row}/output", two.id);
    assert_eq!(two.server.get(&path).status, 404);
    // And never without the token of the app.
    let path = format!("/sessions/{}/rows/{row}/output", one.id);
    let headers = [("Host", "127.0.0.1")];
    assert_eq!(raw(one.server.port, "GET", &path, &headers, "").status, 401);
}

/// Odd characters around a name don't hide it, and odd values are an error and not a crash.
#[tokio::test]
async fn odd_calls_should_be_refused() {
    let home = Home::new(&[]);
    let mut chat = home.start("hello").await;
    chat.done().await;
    let call = caller(&mut chat).await;
    for html in [
        "<svg><style><a href=x></style>",
        "<textarea><script>",
        "<!--><link rel=preconnect>",
        "<p title='<meta >'>",
        "<\0<base>",
        "<a<b>",
        "<form\r>",
        "<template><iframe></template>",
    ] {
        assert!(call(json!({ "title": "x", "html": html })).1, "{html:?}");
    }
    for height in [json!(300.5), json!("300"), json!(1e30), json!([300])] {
        let arguments = json!({ "title": "x", "html": "x", "height": height });
        assert!(call(arguments).1, "{height}");
    }
    for title in ["\u{3164}", "a\nb".repeat(50).as_str(), "\u{2800}", "\u{a0}"] {
        let (said, wrong) = call(json!({ "title": title, "html": "x" }));
        if !wrong {
            chat.until(|event| event["kind"] == "page").await;
            let shown = pages(&chat);
            let shown = shown.last().unwrap()["title"].as_str().unwrap();
            assert!(
                shown.starts_with("<U+"),
                "{title:?} became {shown:?}: {said}"
            );
        }
    }
}
