//! Finding text in a session. `docs/find.md` is the contract.

use serde_json::{Value, json};

use crate::agents::{Chat, Home};
use crate::support::{Server, seed};

fn search(chat: &Chat<'_>, question: &str) -> Value {
    let path = format!("/sessions/{}/search?q={question}", chat.id);
    let answer = chat.server.get(&path);
    assert_eq!(answer.status, 200, "{}", answer.body);
    answer.json()
}

/// Where a text is: the number of its row and how often, and -1 for an output.
fn places(chat: &Chat<'_>, question: &str) -> Vec<(i64, i64)> {
    let found = search(chat, question);
    assert_eq!(found["more"], false);
    let finds = found["finds"].as_array().unwrap().iter();
    let place = |find: &Value| {
        let count = find["count"].as_i64().unwrap();
        let output = find["output"] == true;
        assert!(output || count > 0);
        (
            find["row"].as_i64().unwrap(),
            if output { -1 } else { count },
        )
    };
    finds.map(place).collect()
}

#[tokio::test]
async fn text_should_be_found_in_every_kind_of_row() {
    let home = Home::new(&[]);
    let mut chat = home.start("Um é dois é três").await;
    chat.done().await;
    chat.say("meta-output").await;
    chat.say("Another E, and `code` **here**").await;
    chat.say("plan").await;

    // The message, and the answer that repeats it. Capital letters and accents do not matter.
    assert_eq!(places(&chat, "%C3%89%20DOIS"), [(0, 1), (1, 1)]);
    assert_eq!(places(&chat, "tres"), [(0, 1), (1, 1)]);
    assert_eq!(places(&chat, "e%20dois%20e"), [(0, 1), (1, 1)]);
    assert_eq!(places(&chat, "code%20here"), [(4, 1), (5, 1)]);
    assert_eq!(places(&chat, "**here"), [(4, 1), (5, 1)]);
    // The output of a tool, also over the end of a line.
    assert_eq!(places(&chat, "AN%20ERROR"), [(3, -1)]);
    assert_eq!(places(&chat, "compiling%20an"), [(3, -1)]);
    assert_eq!(places(&chat, "make"), [(3, 1)]);
    let plan = chat.page()["rows"].as_array().unwrap().clone();
    let plan = plan.iter().find(|row| row["type"] == "plan").unwrap();
    let step = plan["entries"][2]["text"].as_str().unwrap();
    let found = search(&chat, &step.replace(' ', "%20"));
    assert_eq!(found["finds"][0]["row"], plan["index"]);

    for nothing in ["", "%20%20", "nowhere%20to%20be%20found"] {
        assert_eq!(
            search(&chat, nothing),
            json!({ "finds": [], "more": false })
        );
    }
    let path = format!("/sessions/{}/search", chat.id);
    let long = "x".repeat(201);
    for (path, status) in [
        (format!("{path}?q={long}"), 400),
        (path, 400),
        ("/sessions/unknown/search?q=a".to_owned(), 404),
    ] {
        assert_eq!(chat.server.get(&path).status, status, "{path}");
    }
}

#[tokio::test]
async fn text_that_still_arrives_should_be_found() {
    let home = Home::new(&[]);
    let mut chat = home.start("slow").await;
    chat.until(|event| event["kind"] == "text_delta").await;
    let rows = chat.page()["rows"].clone();
    assert_eq!(rows[1]["done"], false);
    let word = rows[1]["text"].as_str().unwrap();
    let word = word.split_whitespace().next().unwrap();
    assert_eq!(places(&chat, word)[0].0, 1);
    chat.stop().await;
    chat.done().await;
}

#[test]
fn a_search_should_give_the_last_1000_rows() {
    let folder = tempfile::tempdir().unwrap();
    seed(folder.path(), 1, 20_000);
    let server = Server::start(folder.path());
    let sessions = server.get("/sessions").json();
    let session = &sessions["sessions"][0];
    let path = format!("/sessions/{}/search?q=e", session["id"].as_str().unwrap());
    let found = server.get(&path).json();
    let rows = found["finds"].as_array().unwrap().iter();
    let rows: Vec<_> = rows.map(|find| find["row"].as_i64().unwrap()).collect();
    assert_eq!((rows.len(), &found["more"]), (1_000, &json!(true)));
    assert!(rows.is_sorted());
    assert!(rows[999] >= session["rowCount"].as_i64().unwrap() - 5);
}

#[tokio::test]
async fn what_was_said_should_be_found_in_all_sessions() {
    let home = Home::new(&[]);
    let mut first = home.start("The pool is slow").await;
    first.done().await;
    first.say("blocks The **pool** was\n\nslow here").await;
    let mut second = home.start("blocks Nothing of the kind").await;
    second.done().await;
    let mut third = home.start("Is the POOL slów too?").await;
    third.done().await;
    // The output of a tool doesn't count, and a side chat doesn't either.
    second.say("meta-output").await;
    let side = format!("/sessions/{}/side", first.id);
    home.server
        .post(&side, &json!({ "text": "pool slow pool" }));

    let all = |question: &str| {
        let answer = home.server.get(&format!("/search?q={question}"));
        assert_eq!(answer.status, 200, "{}", answer.body);
        answer.json()
    };
    let found = all("pool%20slow");
    assert_eq!(found["finds"].as_array().unwrap().len(), 1, "{found}");
    assert_eq!(found["finds"][0]["session"], third.id);
    assert_eq!(found["finds"][0]["row"], 1);
    let text = found["finds"][0]["text"].as_str().unwrap();
    assert!(text.ends_with("Is the POOL slów too?"), "{text}");
    let found = all("pool");
    let places: Vec<_> = found["finds"].as_array().unwrap().iter().collect();
    assert_eq!(places.len(), 2, "{found}");
    assert_eq!(places[1]["session"], first.id);
    let text = places[1]["text"].as_str().unwrap();
    assert!(text.ends_with("The pool was slow here"), "{text}");
    assert_eq!(
        first.page()["rows"][places[1]["row"].as_u64().unwrap() as usize]["type"],
        "text"
    );
    for nothing in ["", "%20", "compiling%20an"] {
        assert_eq!(all(nothing), json!({ "finds": [], "more": false }));
    }
    let long = format!("/search?q={}", "x".repeat(201));
    assert_eq!(home.server.get(&long).status, 400);
    assert_eq!(home.server.get("/search").status, 400);
}

#[test]
fn a_search_in_all_sessions_should_end_soon() {
    let folder = tempfile::tempdir().unwrap();
    seed(folder.path(), 40, 2_000);
    let server = Server::start(folder.path());
    let found = server.get("/search?q=e").json();
    assert_eq!(found["finds"].as_array().unwrap().len(), 20);
    assert_eq!(found["more"], true);
    let start = std::time::Instant::now();
    let found = server.get("/search?q=nowhere%20to%20be%20found").json();
    assert_eq!(found["finds"], json!([]));
    eprintln!("nothing in 40 sessions: {:?}", start.elapsed());
}
