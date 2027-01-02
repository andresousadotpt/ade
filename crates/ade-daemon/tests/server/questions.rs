//! Questions from an agent. `docs/sessions.md` is the contract.

use serde_json::{Value, json};

use crate::agents::{Chat, Home, notices, statuses, text};
use crate::helpers::wait;

impl Chat<'_> {
    pub async fn question(&mut self) -> Value {
        let events = self.until(|event| event["kind"] == "question").await;
        let question = events.into_iter().find(|event| event["kind"] == "question");
        question.unwrap()
    }

    pub async fn reply(&mut self, question: &Value, content: Value) {
        self.command(json!({
            "type": "reply", "rowId": question["rowId"], "result": "answered", "content": content
        }))
        .await;
    }

    async fn decline(&mut self, question: &Value) {
        self.command(json!({
            "type": "reply", "rowId": question["rowId"], "result": "declined"
        }))
        .await;
    }

    fn question_row(&self) -> Value {
        let rows = self.page()["rows"].clone();
        let rows = rows.as_array().unwrap().iter();
        rows.rev()
            .find(|row| row["type"] == "question")
            .unwrap()
            .clone()
    }
}

/// What the pretend agent got.
fn reply_in(events: &[Value]) -> Value {
    let text = text(events);
    let (_, reply) = text.split_once("Reply: ").unwrap();
    serde_json::from_str(reply).unwrap()
}

#[tokio::test]
async fn a_question_should_wait_for_a_good_reply() {
    let home = Home::new(&[]);
    let mut chat = home.start("question").await;
    let question = chat.question().await;
    assert_eq!(question["message"], "How should the login work?");
    let fields: Vec<_> = question["fields"]
        .as_array()
        .unwrap()
        .iter()
        .map(|field| {
            let text = |key: &str| field[key].as_str().unwrap_or("-").to_owned();
            (
                text("key"),
                text("type"),
                field["required"] == true,
                text("custom"),
            )
        })
        .collect();
    let field = |key: &str, kind: &str, required, custom: &str| {
        (key.to_owned(), kind.to_owned(), required, custom.to_owned())
    };
    assert_eq!(
        fields,
        [
            field("a_name", "text", true, "-"),
            field("b_method", "choice", true, "b_method_custom"),
            field("c_places", "choices", false, "c_places_note"),
            field("d_tries", "number", false, "-"),
            field("e_remember", "yes_no", false, "-"),
        ]
    );
    let session = chat.page()["session"].clone();
    assert_eq!(
        (&session["status"], &session["waiting"]),
        (&json!("needs_you"), &json!("question"))
    );

    // Wrong replies leave it open.
    chat.reply(&question, json!({ "a_name": "x" })).await;
    assert_eq!(chat.error().await, "\"Method\" needs an answer");
    let good = json!({
        "a_name": "Entrar", "b_method": "With a letter", "c_places": ["phone", "My watch"],
        "d_tries": 5, "e_remember": false,
    });
    let mut split = good.clone();
    split["b_method_custom"] = "x".into();
    chat.reply(&question, split).await;
    chat.error().await;
    assert_eq!(chat.question_row()["state"], "open");
    // It is known also to an app that has not loaded so far back.
    assert_eq!(chat.page()["open"][0], chat.question_row());

    chat.reply(&question, good.clone()).await;
    chat.reply(&question, good.clone()).await;
    assert_eq!(chat.error().await, "This question is no longer open");
    let events = chat.again().await;
    let row = chat.question_row();
    assert_eq!(
        (&row["state"], &row["content"]),
        (&json!("answered"), &good)
    );
    assert_eq!(
        reply_in(&events),
        json!({ "action": "accept", "content": {
            "a_name": "Entrar", "b_method_custom": "With a letter", "c_places": ["phone"],
            "c_places_note": "My watch", "d_tries": 5, "e_remember": false,
        }})
    );
    assert_eq!(
        statuses(&events),
        ["running", "needs_you", "running", "done"]
    );
    assert_eq!(chat.page()["session"]["waiting"], Value::Null);

    chat.send("question-one").await;
    let question = chat.question().await;
    chat.decline(&question).await;
    assert_eq!(reply_in(&chat.done().await), json!({ "action": "decline" }));
    let row = chat.question_row();
    assert_eq!(
        (&row["state"], &row["content"]),
        (&json!("declined"), &Value::Null)
    );
}

#[tokio::test]
async fn a_question_should_end_with_its_turn() {
    let mut home = Home::new(&[]);
    let mut chat = home.start("question-one").await;
    chat.question().await;
    chat.stop().await;
    chat.done().await;
    assert_eq!(chat.question_row()["state"], "cancelled");

    // The agent takes it back, or ends the turn without waiting.
    for (word, end) in [
        ("question-withdraw", Some(json!(-32800))),
        ("question-late", None),
    ] {
        let events = chat.say(word).await;
        assert!(events.iter().any(|event| event["kind"] == "question"));
        if end.is_some() {
            reply_in(&events);
        }
        assert_eq!(chat.question_row()["state"], "cancelled", "{word}");
        chat.closed_rows();
        assert!(text(&chat.say("hello").await).starts_with("Hello!"));
    }

    // The server ends.
    chat.send("question-one").await;
    chat.question().await;
    let id = chat.id.clone();
    drop(chat);
    home.restart();
    let chat = home.watch(&id).await;
    assert_eq!(chat.question_row()["state"], "cancelled");
    // The agent goes on without it.
    let is_done = || (chat.page()["session"]["status"] == "done").then_some(());
    wait("the end of the turn", is_done).await;
}

#[tokio::test]
async fn a_question_that_cannot_be_shown_should_be_refused() {
    let home = Home::new(&[]);
    let mut chat = home.start("hello").await;
    chat.done().await;
    for word in ["question-big", "question-odd", "question-link"] {
        let events = chat.say(word).await;
        assert_eq!(reply_in(&events), json!(-32602), "{word}");
        assert!(notices(&events)[0].contains("cannot show"), "{word}");
    }
}
