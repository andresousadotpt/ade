//! Choosing the model, and how hard it thinks. `docs/sessions.md` is the contract.

use serde_json::{Value, json};

use crate::agents::{Chat, Home, agents_of, notices, text};

impl Chat<'_> {
    fn options(&self) -> Value {
        let path = format!("/sessions/{}/options", self.id);
        self.server.get(&path).json()["options"].clone()
    }

    /// The values that the app shows.
    fn values(&self) -> Vec<String> {
        let options = self.options();
        let options = options.as_array().unwrap().iter();
        options
            .map(|option| option["value"].as_str().unwrap().to_owned())
            .collect()
    }

    async fn choose(&mut self, option: &str, value: &str) {
        self.command(json!({ "type": "set_option", "optionId": option, "value": value }))
            .await;
    }

    /// Asks again each time that the server says so, until the app shows this value.
    async fn shows(&mut self, value: &str) {
        while !self.values().iter().any(|shown| shown == value) {
            self.told().await;
        }
    }

    async fn told(&mut self) {
        loop {
            let message = self.socket.next().await.unwrap();
            match message["type"].as_str().unwrap() {
                "options" => return assert_eq!(message["sessionId"], self.id),
                "events" => {
                    let events = message["events"].as_array().unwrap();
                    self.events.extend(events.iter().cloned());
                }
                _ => {}
            }
        }
    }
}

#[tokio::test]
async fn a_choice_should_count_before_the_next_message() {
    let home = Home::new(&["--many-models"]);
    let offered = |agent: &str| home.server.get(&format!("/agents/{agent}/options")).json();
    assert_eq!(offered("fake"), json!({ "options": [] }));
    assert_eq!(home.server.get("/agents/nobody/options").status, 404);
    // Nothing is offered yet, so nothing can be chosen.
    let body = json!({
        "agent": "fake", "text": "model", "folder": home.project(), "options": { "model": "large" }
    });
    assert_eq!(home.server.try_post("/sessions", &body).status, 400);

    let mut chat = home.start("model").await;
    assert_eq!(text(&chat.done().await), "small medium");
    let options = chat.options();
    let model = &options[0];
    assert_eq!(
        (&model["id"], &model["category"], &model["value"]),
        (&json!("model"), &json!("model"), &json!("small"))
    );
    assert_eq!(model["choices"].as_array().unwrap().len(), 34);
    assert_eq!(
        model["choices"][1],
        json!({
            "value": "large", "name": "Large", "description": "The large model",
            "group": "Strong",
        })
    );
    assert_eq!(options[1]["category"], "thought_level");
    assert_eq!(options.as_array().unwrap().len(), 2, "the mode is offered");
    assert_eq!(offered("fake")["options"], options);
    assert_eq!(chat.page()["session"]["model"], "Small");

    // The agent rests, so it changes at once, and then offers more.
    chat.choose("model", "large").await;
    while chat.options()[1]["choices"].as_array().unwrap().len() != 3 {
        chat.told().await;
    }
    chat.choose("effort", "high").await;
    chat.shows("high").await;
    assert_eq!(chat.values(), ["large", "high"]);
    assert_eq!(chat.page()["session"]["model"], "Large");
    assert_eq!(text(&chat.say("model").await), "large high");
    for (option, value) in [("model", "made-up"), ("mode", "auto"), ("other", "x")] {
        chat.choose(option, value).await;
        assert!(chat.error().await.contains("does not offer"), "{option}");
    }

    // For the first message. The agent's own choice for other sessions stays.
    let mut more = body;
    more["folder"] = Value::Null;
    let mut other = home.start_more(more).await;
    assert_eq!(text(&other.done().await), "large medium");
    assert_eq!(offered("fake")["options"][0]["value"], "small");
}

#[tokio::test]
async fn a_choice_should_last_and_bring_back_the_mode() {
    let mut home = Home::new(&[]);
    let mut chat = home.start("slow").await;
    chat.until(|event| event["kind"] == "text_delta").await;
    // While the agent works, the choice waits.
    chat.choose("model", "loose").await;
    chat.shows("loose").await;
    chat.stop().await;
    chat.done().await;
    assert_eq!(text(&chat.say("model").await), "loose medium");
    // This model has brought the mode that never asks.
    assert_eq!(text(&chat.say("mode").await), "ask");

    // The agent has forgotten it after a restart, and ADE has not.
    let id = chat.id.clone();
    drop(chat);
    home.restart();
    let mut chat = home.watch(&id).await;
    let all = chat.page()["seq"].clone();
    chat.until(|event| event["seq"] == all).await;
    assert_eq!(agents_of(&home.server), [""; 0]);
    chat.choose("model", "large").await;
    chat.shows("large").await;
    assert_eq!(text(&chat.say("model").await), "large medium");

    // The agent can also choose another model by itself. The user's choice comes back.
    chat.choose("model", "small").await;
    chat.say("own-model").await;
    assert_eq!(text(&chat.say("model").await), "small medium");
}

#[tokio::test]
async fn a_refused_choice_should_stop_the_message() {
    for (flags, model) in [(&[][..], "broken"), (&["--ignore-model"], "large")] {
        let home = Home::new(flags);
        let mut chat = home.start("slow").await;
        chat.until(|event| event["kind"] == "text_delta").await;
        chat.choose("model", model).await;
        chat.shows(model).await;
        chat.stop().await;
        chat.done().await;
        let events = chat.say("model").await;
        let notice = notices(&events)[0];
        assert!(notice.contains("did not accept"), "{notice}");
        assert!(notice.contains("did not send your message"), "{notice}");
        assert_eq!(text(&events), "", "the message was sent");
        // The app shows what the agent really uses, and the user can go on with that.
        assert_eq!(chat.values()[0], "small");
        assert_eq!(text(&chat.say("model").await), "small medium");
        // At rest, the user reads it at once.
        chat.choose("model", model).await;
        let events = chat.until(|event| event["kind"] == "notice").await;
        assert!(!notices(&events)[0].contains("message"));
        assert_eq!(chat.page()["session"]["model"], "Small");
        assert_eq!(text(&chat.say("mode").await), "ask");
    }
}

#[tokio::test]
async fn commands_of_the_agent_should_be_there_also_after_a_restart() {
    let mut home = Home::new(&[]);
    let mut chat = home.start("hello").await;
    chat.done().await;
    let path = format!("/sessions/{}/commands", chat.id);
    let first = json!({ "commands": [
        {
            "name": "review",
            "description": "Look at the changes and say what is wrong",
            "hint": "what to look at",
        },
        { "name": "blocks", "description": "Say the parts of this message", "hint": null },
        {
            "name": "long:name",
            "description": "A command with a colon in its name",
            "hint": null,
        },
    ] });
    assert_eq!(home.server.get(&path).json(), first);
    chat.command(json!({ "type": "prompt", "text": "own-commands" }))
        .await;
    let later = json!({ "commands": [{ "name": "later", "description": "New", "hint": null }] });
    while home.server.get(&path).json() != later {
        let message = chat.socket.next_of("commands").await;
        assert_eq!(message["sessionId"], chat.id);
    }

    // An app can ask before the agent says something, and subscribe after it. It hears of it once.
    let mut late = home.server.connect().await;
    let after = json!({ "type": "subscribe", "sessionId": chat.id, "afterSeq": 0 });
    late.send(after).await;
    for kind in ["options", "commands"] {
        assert_eq!(late.next_of(kind).await["sessionId"], chat.id);
    }
    assert_eq!(home.server.get("/sessions/nobody/commands").status, 404);
    drop(chat);

    home.restart();
    assert_eq!(home.server.get(&path).json(), later);
}
