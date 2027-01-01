//! Time, turns, tokens and cost. `docs/usage.md` is the contract.

use std::time::Instant;

use rusqlite::{Connection, params};
use serde_json::{Value, json};

use crate::agents::Home;

const DAY: i64 = 86_400_000;

fn usage(home: &Home, days: u32) -> Value {
    let answer = home.server.get(&format!("/usage?zone=UTC&days={days}"));
    assert_eq!(answer.status, 200, "{}", answer.body);
    answer.json()
}

/// A message after which the pretend agent says this about itself.
fn says(updates: Value, more: Value) -> String {
    let mut said = json!({ "updates": updates });
    for (name, value) in more.as_object().unwrap() {
        said[name] = value.clone();
    }
    format!("usage {said}")
}

fn call(model: Value, input: i64, cached: i64, output: i64) -> Value {
    json!({
        "sessionUpdate": "token_usage",
        "model": model,
        "usage": {
            "totalTokens": input + output, "inputTokens": input, "outputTokens": output,
            "cachedReadTokens": cached,
        },
    })
}

fn cost(amount: f64) -> Value {
    json!({
        "sessionUpdate": "usage_update", "used": 1, "size": 2,
        "cost": { "amount": amount, "currency": "USD" },
    })
}

/// Tokens of a sum: new input, cached, output, all.
fn tokens(sum: &Value) -> [&Value; 4] {
    ["input", "cached", "output", "tokens"].map(|name| &sum[name])
}

#[tokio::test]
async fn what_an_agent_says_should_be_counted_once() {
    let mut home = Home::new(&[]);
    let first = says(
        json!([
            call("big".into(), 100, 60, 10),
            cost(0.2),
            call("small".into(), 5, 0, 5),
            cost(0.25)
        ]),
        // The same again, at the end of the turn.
        json!({ "usage": { "totalTokens": 120, "inputTokens": 105, "outputTokens": 15 } }),
    );
    let mut chat = home.start(&first).await;
    chat.done().await;
    chat.say(&says(
        json!([call("big".into(), 200, 100, 20), cost(1.0)]),
        json!({}),
    ))
    .await;
    let all = usage(&home, 30);
    let total = &all["total"];
    assert_eq!(
        (&total["sessions"], &total["turns"], &total["costs"]),
        (
            &json!(1),
            &json!(2),
            &json!([{ "currency": "USD", "amount": 1.0 }])
        )
    );
    assert_eq!(
        tokens(total),
        [&json!(145), &json!(160), &json!(35), &json!(340)]
    );
    let models: Vec<_> = all["models"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| {
            (
                &m["name"],
                &m["chosen"],
                &m["turns"],
                &m["tokens"],
                &m["costs"],
            )
        })
        .collect();
    // No agent says how a cost is divided.
    let costs = json!([{ "currency": "USD", "amount": 1.0 }]);
    assert_eq!(
        models,
        [
            (&json!("big"), &json!(false), &json!(2), &json!(330), &costs),
            (
                &json!("small"),
                &json!(false),
                &json!(0),
                &json!(10),
                &json!([])
            ),
        ]
    );
    assert_eq!(all["agents"][0]["gaps"], json!({ "tokens": 0, "cost": 0 }));
    assert_eq!(all["sessions"][0]["id"], chat.id);
    let bars = all["bars"].as_array().unwrap();
    assert_eq!(
        (bars.len(), &bars[29]["agents"][0]["turns"]),
        (30, &json!(2))
    );
    assert_eq!(usage(&home, 1)["bars"].as_array().unwrap().len(), 24);

    // A new process goes on where the last one was, and then one begins again at 0.
    drop(chat);
    let id = all["sessions"][0]["id"].as_str().unwrap().to_owned();
    home.restart();
    let mut chat = home.watch(&id).await;
    chat.done().await;
    chat.say(&says(json!([cost(1.5)]), json!({}))).await;
    chat.say(&says(json!([cost(0.125)]), json!({}))).await;
    assert_eq!(usage(&home, 7)["total"]["costs"][0]["amount"], 1.625);
}

#[tokio::test]
async fn what_an_agent_does_not_say_should_be_a_gap() {
    let home = Home::new(&[]);
    let mut chat = home.start("hello").await;
    chat.done().await;
    let all = usage(&home, 7);
    assert_eq!(tokens(&all["total"]), [&Value::Null; 4]);
    assert_eq!(all["total"]["costs"], json!([]));
    assert_eq!(all["agents"][0]["gaps"], json!({ "tokens": 1, "cost": 1 }));
    assert_eq!(
        (&all["models"][0]["name"], &all["models"][0]["chosen"]),
        (&json!("Small"), &json!(true))
    );
    // An agent with no price says 0, and an older one says its tokens at the end.
    let old = says(
        json!([cost(0.0)]),
        json!({ "usage": { "totalTokens": 50, "inputTokens": 10, "outputTokens": 10, "cachedReadTokens": 30 } }),
    );
    chat.say(&old).await;
    let all = usage(&home, 7);
    assert_eq!(
        tokens(&all["total"]),
        [&json!(10), &json!(30), &json!(10), &json!(50)]
    );
    assert_eq!(all["agents"][0]["gaps"], json!({ "tokens": 1, "cost": 2 }));
    // What ADE can't read ends nothing.
    for strange in [
        json!({ "sessionUpdate": "token_usage" }),
        json!({ "sessionUpdate": "token_usage", "usage": { "totalTokens": -5 } }),
        json!({ "sessionUpdate": "usage_update", "cost": { "amount": "much" } }),
        json!({ "sessionUpdate": "usage_update", "used": 1, "size": 2, "cost": null }),
    ] {
        chat.say(&says(json!([strange]), json!({ "usage": "none" })))
            .await;
    }
    let after = usage(&home, 7);
    assert_eq!(
        (&after["total"]["turns"], tokens(&after["total"])),
        (&json!(6), tokens(&all["total"]))
    );
}

#[tokio::test]
async fn the_time_should_be_without_the_wait_for_the_user() {
    let home = Home::new(&[]);
    let mut chat = home.start("ask").await;
    let ask = chat.asks(1).await.remove(0);
    tokio::time::sleep(std::time::Duration::from_millis(900)).await;
    chat.answer(&ask, "reject").await;
    chat.done().await;
    let waited = usage(&home, 7)["total"]["ms"].as_i64().unwrap();
    assert!(waited < 900, "{waited}");
    chat.say(&says(json!([]), json!({ "ms": 400 }))).await;
    let worked = usage(&home, 7)["total"]["ms"].as_i64().unwrap() - waited;
    assert!((400..2_000).contains(&worked), "{worked}");
}

#[test]
fn a_phone_should_not_read_it() {
    let (_app, home) = crate::phones::home();
    let phone = crate::phones::connect(&home.server, "phone");
    for path in ["/usage?zone=UTC&days=7", "/usage/year?zone=UTC&year=2026"] {
        assert_eq!(home.server.get(path).status, 200, "{path}");
        assert!(phone.get(path).status >= 400, "{path}");
    }
}

#[tokio::test]
async fn wrong_questions_should_be_refused() {
    let home = Home::new(&[]);
    for path in [
        "/usage?zone=Nowhere&days=7",
        "/usage?zone=UTC&days=8",
        "/usage?days=7",
        "/usage/year?zone=UTC&year=1",
    ] {
        assert_eq!(home.server.get(path).status, 400, "{path}");
    }
    let empty = usage(&home, 90);
    assert_eq!(
        (&empty["since"], &empty["total"]["turns"]),
        (&Value::Null, &json!(0))
    );
}

/// A year with 40 turns each day. Every number is known.
fn fill(home: &Home, now: i64) {
    let mut conn = Connection::open(home.folder.path().join("ade.sqlite3")).unwrap();
    let tx = conn.transaction().unwrap();
    for num in 1..=20 {
        tx.execute(
            "INSERT INTO sessions
                 (num, id, title, project, agent, status, last_seq, row_count, updated_at)
             VALUES (?1, ?2, ?2, 'acme-api', 'claude', 'done', 0, 0, 0)",
            params![num, format!("s{num}")],
        )
        .unwrap();
    }
    for day in 0..365 {
        for turn in 0..40 {
            let num = day * 40 + turn + 1;
            let ended = now - day * DAY - turn * 60_000;
            let agent = ["claude", "codex"][turn as usize % 2];
            // Codex says no cost.
            let cost = (agent == "claude").then_some(250_000);
            tx.execute(
                "INSERT INTO usage_turns VALUES
                     (?1, ?2, ?3, ?4, ?4, ?5, ?6, ?7, 1000, 'Chosen', ?8, ?9)",
                params![
                    num,
                    1 + (day * 4 + turn / 10) % 20,
                    agent,
                    ["acme-api", "storefront"][turn as usize / 20],
                    turn == 0,
                    ended - 1_000,
                    ended,
                    cost,
                    cost.map(|_| "USD"),
                ],
            )
            .unwrap();
            for model in [Some("big"), None] {
                tx.execute(
                    "INSERT INTO usage_tokens VALUES (?1, ?2, 10, 70, 20, 100)",
                    params![num, model],
                )
                .unwrap();
            }
        }
    }
    tx.commit().unwrap();
}

#[tokio::test]
async fn a_known_year_should_add_up_and_be_there_at_once() {
    let home = Home::new(&[]);
    // Noon, so that all turns of a day are on that day.
    let today = home.server.get("/usage?zone=UTC&days=7").json()["bars"][6]["at"].as_i64();
    let noon = today.unwrap() + DAY / 2;
    fill(&home, noon);
    for days in [7, 30, 90] {
        let all = usage(&home, days);
        let turns = i64::from(days) * 40;
        let total = &all["total"];
        assert_eq!(
            (&total["turns"], &total["ms"], &total["costs"]),
            (
                &json!(turns),
                &json!(turns * 1_000),
                &json!([{ "currency": "USD", "amount": turns as f64 / 8.0 }])
            )
        );
        assert_eq!(
            tokens(total),
            [20, 140, 40, 200]
                .map(|each| json!(turns * each))
                .each_ref()
        );
        // Each list has the same sum.
        for list in ["agents", "projects", "sessions", "models"] {
            for name in ["turns", "ms", "tokens", "input", "cached", "output"] {
                let parts = all[list].as_array().unwrap().iter();
                let sum: i64 = parts.filter_map(|part| part[name].as_i64()).sum();
                assert_eq!(json!(sum), total[name], "{list} {name}");
            }
        }
        let bars = all["bars"].as_array().unwrap();
        assert_eq!(bars.len(), days as usize);
        for bar in bars {
            assert_eq!(
                (&bar["agents"][0]["turns"], &bar["agents"][1]["turns"]),
                (&json!(20), &json!(20))
            );
            assert_eq!(
                (&bar["total"]["turns"], &bar["total"]["sessions"]),
                (&json!(40), &json!(4))
            );
        }
        assert_eq!(
            all["agents"][1]["gaps"],
            json!({ "tokens": 0, "cost": turns / 2 })
        );
    }
    let now = Instant::now();
    usage(&home, 90);
    let quarter = now.elapsed();
    let now = Instant::now();
    let year = home.server.get("/usage/year?zone=UTC&year=2026").json();
    let took = now.elapsed();
    println!("90 days in {quarter:?}, a year in {took:?}");
    assert_eq!(year["days"].as_array().unwrap().len(), 365);
    // 4 sessions each day, which come again after 5 days.
    let days = year["days"].as_array().unwrap();
    assert!(
        days.iter()
            .filter_map(Value::as_i64)
            .all(|n| n == 0 || n == 4)
    );
    assert_eq!(year["sessions"], 20);
}
