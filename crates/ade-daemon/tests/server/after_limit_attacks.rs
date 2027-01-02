//! Attacks on what goes on by itself after a limit. `docs/chat.md` is the contract.

use std::time::Duration;

use rusqlite::Connection;
use serde_json::{Value, json};
use tokio::time::sleep;

use crate::agents::{Chat, Home};
use crate::changes::repository;
use crate::helpers::wait;
use crate::phones::{ORIGIN, connect, make_app};
use crate::schedules::{HOUR, Timed};
use crate::support::{Answer, raw};

/// What ADE adds to the end of a limit.
const MARGIN: i64 = 2_000;

fn set(home: &Home, name: &str, content: Value) {
    let body = json!({ "item": format!("setting/{name}"), "content": content });
    home.server.post("/shared/items", &body);
}

fn now() -> i64 {
    jiff::Timestamp::now().as_millisecond()
}

fn limit(chat: &Chat<'_>) -> Value {
    chat.page()["session"]["limit"].clone()
}

async fn then(chat: &mut Chat<'_>, then: &str) {
    chat.command(json!({ "type": "after_limit", "then": then }))
        .await;
}

/// The session waits for the end of its limit. Gives that time.
async fn waits(chat: &Chat<'_>) -> i64 {
    wait("it to wait", || {
        let limit = limit(chat);
        (limit["waits"] == true).then(|| limit["until"].as_i64().unwrap())
    })
    .await
}

/// A session whose turn a limit has ended, and which waits for its end.
async fn waiting<'a>(home: &'a Home, text: &str) -> (Chat<'a>, i64) {
    let mut chat = home.start(text).await;
    chat.done().await;
    then(&mut chat, "wait").await;
    let until = waits(&chat).await;
    (chat, until)
}

async fn sleep_until(at: i64) {
    sleep(Duration::from_millis(
        u64::try_from(at - now()).unwrap_or_default(),
    ))
    .await;
}

/// How often ADE let it go on.
fn went_on(chat: &Chat<'_>) -> usize {
    let page = chat.page();
    let rows = page["rows"].as_array().unwrap();
    rows.iter().filter(|row| row["from"] == "ade").count()
}

fn notices(chat: &Chat<'_>) -> Vec<String> {
    let page = chat.page();
    let rows = page["rows"].as_array().unwrap().iter();
    let notices = rows.filter(|row| row["type"] == "notice");
    notices
        .map(|row| row["text"].as_str().unwrap().to_owned())
        .collect()
}

fn database(home: &Home) -> Connection {
    let conn = Connection::open(home.folder.path().join("ade.sqlite3")).unwrap();
    conn.busy_timeout(Duration::from_secs(5)).unwrap();
    conn
}

/// Its agents take all the time that they get to end, 1.5 seconds. Meanwhile, their session does
/// nothing else.
fn slow_to_end(home: &mut Home) {
    let file = home.folder.path().join("agents.json");
    let mut agents: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    for agent in agents.as_object_mut().unwrap().values_mut() {
        let program = agent["command"].as_str().unwrap().to_owned();
        agent["command"] = "/bin/sh".into();
        agent["args"] = json!(["-c", format!("trap '' TERM; '{program}'; sleep 9")]);
    }
    std::fs::write(file, agents.to_string()).unwrap();
    home.restart();
}

/// Settles a session, while the test goes on.
fn settle(home: &Home, id: &str) -> std::thread::JoinHandle<Answer> {
    let (port, token) = (home.server.port, home.server.token.clone());
    let path = format!("/sessions/{id}/settle");
    std::thread::spawn(move || {
        let token = format!("Bearer {token}");
        let headers = [
            ("Host", "127.0.0.1"),
            ("Authorization", token.as_str()),
            ("Content-Type", "application/json"),
        ];
        raw(port, "POST", &path, &headers, r#"{"settled":true}"#)
    })
}

/// The prompt that a limit refuses, which ends at this time.
fn until_then(at: i64) -> String {
    let at = jiff::Timestamp::from_millisecond(at).unwrap();
    let data = json!({ "resetsAt": at.to_string() });
    let error = json!({ "code": -32003, "message": "used up", "data": data });
    format!("refuse-raw {error}")
}

// ---- Loops ----

/// "When a limit ends the turn twice in a row, each time less than 5 minutes after it went on, it
/// waits for the user." The time until the limit ends must not count as time that it worked.
#[tokio::test]
async fn a_long_limit_should_not_begin_the_count_again() {
    let home = Home::new(&["--always-limit=3"]);
    set(&home, "after-limit", json!("go-on"));
    let chat = home.start("hello").await;
    let conn = database(&home);
    for before in 0..4 {
        // Each limit lasts 6 minutes: what went on did so 6 minutes earlier.
        let more = wait("it to wait, or to give up", || {
            let page = chat.page();
            if page["session"]["status"] != "done" || went_on(&chat) < before {
                return None;
            }
            page["session"]["limit"]["waits"].as_bool()
        })
        .await;
        if !more {
            break;
        }
        conn.execute("UPDATE live SET tried_at = tried_at - 360000", [])
            .unwrap();
        wait("it to go on", || (went_on(&chat) > before).then_some(())).await;
    }
    assert!(went_on(&chat) <= 2, "it went on {} times", went_on(&chat));
}

/// A bad agent works for a while each time, and then a limit ends at once.
#[tokio::test]
async fn it_should_not_go_on_for_ever_without_the_user() {
    let home = Home::new(&["--always-limit=2"]);
    set(&home, "after-limit", json!("go-on"));
    let mut chat = home.start("hello").await;
    chat.done().await;
    waits(&chat).await;
    let conn = database(&home);
    conn.execute("UPDATE live SET alone = 9", []).unwrap();
    wait("the last time", || {
        let limit = limit(&chat);
        (went_on(&chat) == 1 && limit["waits"] == false).then_some(())
    })
    .await;
    // A message of the user begins the count again
    chat.send("hello").await;
    waits(&chat).await;
}

#[tokio::test]
async fn a_limit_that_ends_far_away_should_wait_for_the_user() {
    let home = Home::new(&[]);
    set(&home, "after-limit", json!("go-on"));
    let mut chat = home.start(&until_then(now() + 40 * 24 * HOUR)).await;
    chat.done().await;
    assert_eq!(limit(&chat)["waits"], false);
    assert!(limit(&chat)["until"].is_i64());
    chat.say("limit 600").await;
    assert_eq!(limit(&chat)["waits"], true);
}

/// It knows nothing of limits, and leaves the old one where it is.
#[tokio::test]
async fn what_an_older_ade_did_since_should_end_the_wait() {
    let mut home = Home::new(&[]);
    let (chat, _) = waiting(&home, "limit 600").await;
    let id = chat.id.clone();
    drop(chat);
    home.restart();
    let chat = home.watch(&id).await;
    assert_eq!(limit(&chat)["waits"], true);
    drop(chat);
    let earlier = "UPDATE sessions SET limited = json_set(limited, '$.since', 5)";
    let _ = home.server.child.kill();
    let _ = home.server.child.wait();
    database(&home).execute(earlier, []).unwrap();
    home.restart();
    let chat = home.watch(&id).await;
    assert_eq!(limit(&chat), Value::Null);
}

// ---- What the user did counts ----

/// "A message of the user, a stop and Settle end the wait."
#[tokio::test]
async fn a_stop_should_end_the_wait() {
    let home = Home::new(&[]);
    let (mut chat, until) = waiting(&home, "limit 3").await;
    chat.stop().await;
    sleep_until(until + MARGIN + 2_000).await;
    assert_eq!(went_on(&chat), 0, "it went on after a stop");
}

/// The wake-up comes while ADE ends the agent of a session that the user settles.
#[tokio::test]
async fn settling_at_that_moment_should_win() {
    let mut home = Home::new(&[]);
    slow_to_end(&mut home);
    let mut woken = 0;
    for _ in 0..3 {
        let (chat, until) = waiting(&home, "limit 2").await;
        sleep_until(until + MARGIN - 700).await;
        let answer = settle(&home, &chat.id);
        sleep(Duration::from_millis(3_000)).await;
        answer.join().unwrap();
        assert_eq!(chat.page()["session"]["settled"], true);
        woken += went_on(&chat);
    }
    assert_eq!(woken, 0, "sessions went on that the user had settled");
}

/// Two sessions wait, and the first one needs room for its agent, which takes 1.5 seconds. Gives the
/// second one, in that moment.
async fn decided_already(home: &Home) -> Chat<'_> {
    let until = now() + 6_000;
    let (first, _) = waiting(home, &until_then(until - 1)).await;
    for _ in 0..3 {
        home.start("hello").await.done().await;
    }
    let (second, _) = waiting(home, &until_then(until)).await;
    sleep_until(until + MARGIN + 300).await;
    assert_eq!((went_on(&first), went_on(&second)), (0, 0));
    assert_eq!(limit(&second)["waits"], true, "the moment is over already");
    second
}

#[tokio::test]
async fn an_old_wake_up_should_not_count_for_a_new_limit() {
    let mut home = Home::new(&[]);
    slow_to_end(&mut home);
    set(&home, "after-limit", json!("go-on"));
    let mut chat = decided_already(&home).await;
    chat.say("limit 600").await;
    let until = waits(&chat).await;
    sleep(Duration::from_millis(2_500)).await;
    assert_eq!(went_on(&chat), 0, "{} s too early", (until - now()) / 1_000);
}

#[tokio::test]
async fn an_old_wake_up_should_say_nothing_to_a_user_who_was_faster() {
    let mut home = Home::new(&[]);
    slow_to_end(&mut home);
    let mut chat = decided_already(&home).await;
    chat.say("hi").await;
    let before = notices(&chat);
    sleep(Duration::from_millis(2_500)).await;
    assert_eq!(notices(&chat), before);
}

/// ADE's own limit is reached when the wake-up comes, and the user has gone on already.
#[tokio::test]
async fn waiting_longer_should_not_begin_again_for_a_session_that_works() {
    let mut home = Home::new(&[]);
    slow_to_end(&mut home);
    let cost = json!({
        "sessionUpdate": "usage_update", "used": 1, "size": 2,
        "cost": { "amount": 2, "currency": "USD" },
    });
    let usage = json!({ "updates": [cost], "usage": {} });
    home.start(&format!("usage {usage}")).await.done().await;
    let mut chat = decided_already(&home).await;
    chat.send("slow 3000").await;
    chat.until(|event| event["kind"] == "text_delta").await;
    let most = json!({ "hours": null, "cost": { "amount": 1, "currency": "USD" } });
    set(&home, "limits", most);
    sleep(Duration::from_millis(1_800)).await;
    chat.done().await;
    assert_eq!(limit(&chat), Value::Null, "after a turn that ended well");
}

#[tokio::test]
async fn turning_the_setting_off_should_end_the_waits_that_it_began() {
    let home = Home::new(&[]);
    set(&home, "after-limit", json!("go-on"));
    sleep(Duration::from_millis(500)).await;
    let mut chat = home.start("limit 4").await;
    chat.done().await;
    let until = waits(&chat).await;
    set(&home, "after-limit", json!("wait"));
    sleep_until(until + MARGIN + 2_000).await;
    assert_eq!(went_on(&chat), 0, "it went on with the setting off");
}

#[tokio::test]
async fn two_apps_should_start_one_turn() {
    let home = Home::new(&[]);
    let (mut one, _) = waiting(&home, "limit 600").await;
    let mut two = home.watch(&one.id).await;
    tokio::join!(then(&mut one, "now"), then(&mut two, "now"));
    sleep(Duration::from_millis(1_500)).await;
    assert_eq!(went_on(&one), 1);
}

// ---- Who may ----

#[tokio::test]
async fn only_ade_should_say_that_a_limit_has_ended() {
    let home = Home::new(&[]);
    let (mut chat, _) = waiting(&home, "limit 600").await;
    for odd in [
        json!("ended"),
        json!({ "ended": { "start": 0 } }),
        json!(null),
    ] {
        chat.command(json!({ "type": "after_limit", "then": odd }))
            .await;
        chat.socket.next_of("error").await;
    }
    assert_eq!((went_on(&chat), &limit(&chat)["waits"]), (0, &json!(true)));
}

/// "There is no such line for a helper, a side chat, a run of a schedule".
#[tokio::test]
async fn sessions_of_others_should_not_go_on() {
    let home = Home::new(&[]);
    repository(&home);
    set(&home, "after-limit", json!("go-on"));
    sleep(Duration::from_millis(500)).await;
    let mut main = home.start("hello").await;
    main.done().await;
    let helper = main.hands("Look", "limit 1", json!({})).await;
    let helper = wait("the helper", || {
        let row = main.task_row(&helper);
        row["helper"]["session"].as_str().map(str::to_owned)
    })
    .await;
    let path = format!("/sessions/{}/side", main.id);
    let side = home.server.post(&path, &json!({ "text": "limit 1" }));
    let side = side.json()["session"]["id"].as_str().unwrap().to_owned();
    sleep(Duration::from_millis(5_000)).await;
    for id in [helper, side] {
        let mut chat = home.watch(&id).await;
        assert_eq!((limit(&chat), went_on(&chat)), (Value::Null, 0));
        then(&mut chat, "now").await;
        chat.error().await;
    }
}

#[tokio::test]
async fn the_run_of_a_schedule_should_not_go_on() {
    let timed = Timed::new();
    set(&timed.home, "after-limit", json!("go-on"));
    let id = timed.save(&timed.schedule("limit 1", json!({})));
    timed.set(2 * HOUR);
    assert_eq!(timed.ended(&id, 1).await["state"], "failed");
    sleep(Duration::from_millis(4_000)).await;
    let all = timed.home.server.get("/sessions").json();
    let id = all["sessions"][0]["id"].as_str().unwrap().to_owned();
    let mut chat = timed.home.watch(&id).await;
    assert_eq!((limit(&chat), went_on(&chat)), (Value::Null, 0));
    then(&mut chat, "now").await;
    chat.error().await;
}

/// A helper still works when the limit ends the turn of its asker, and ends before the limit does.
#[tokio::test]
async fn the_end_of_a_helper_should_not_end_the_wait() {
    let home = Home::new(&[]);
    repository(&home);
    set(&home, "after-limit", json!("go-on"));
    sleep(Duration::from_millis(500)).await;
    let mut chat = home.start("hello").await;
    chat.done().await;
    chat.hands("Look", "slow 3000", json!({})).await;
    chat.send("limit 6").await;
    let until = waits(&chat).await;
    sleep_until(until - 500).await;
    assert_eq!(
        (limit(&chat)["waits"].clone(), went_on(&chat)),
        (json!(true), 0)
    );
    sleep_until(until + MARGIN + 1_500).await;
    assert!(went_on(&chat) > 0);
}

/// The phone shows the line with its buttons.
#[tokio::test]
async fn the_buttons_on_the_phone_should_work() {
    let files = tempfile::tempdir().unwrap();
    let app = make_app(files.path());
    let phone = [
        "--phone-port",
        "0",
        "--phone-origin",
        ORIGIN,
        "--phone-files",
        &app,
    ];
    let home = Home::with(&[], &phone);
    let (chat, _) = waiting(&home, "limit 600").await;
    let mut socket = connect(&home.server, "phone").socket().await;
    socket
        .send(json!({ "type": "after_limit", "sessionId": chat.id, "then": "rest" }))
        .await;
    sleep(Duration::from_millis(500)).await;
    let now = limit(&chat)["waits"].clone();
    if now == true {
        panic!("{}", socket.next_of("error").await);
    }
}

// ---- What the agent says ----

/// "Everything else in the data is for others, and may have any shape."
#[tokio::test]
async fn odd_data_in_an_error_should_not_end_the_agent() {
    let home = Home::new(&[]);
    let mut chat = home.start("hello").await;
    chat.done().await;
    let deep = format!("{}1{}", "[".repeat(200), "]".repeat(200));
    let mut wrong = Vec::new();
    for data in [
        &*deep,
        "1e999",
        r#""\ud800""#,
        "null",
        "[]",
        "7",
        r#"{"resetsAt":1e99}"#,
    ] {
        let text = format!(r#"refuse-raw {{"code":-32603,"message":"own words","data":{data}}}"#);
        chat.say(&text).await;
        let last = notices(&chat).pop().unwrap();
        if !last.ends_with("own words") {
            wrong.push((data.chars().take(20).collect::<String>(), last));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[tokio::test]
async fn odd_times_and_texts_should_do_no_harm() {
    let home = Home::new(&[]);
    set(&home, "after-limit", json!("go-on"));
    sleep(Duration::from_millis(500)).await;
    let mut chat = home.start("hello").await;
    chat.done().await;
    let at = [
        r#""9999-12-30T22:00:00Z""#,
        r#""+099999-01-01T00:00:00Z""#,
        r#""-009999-01-01T00:00:00Z""#,
        r#""1970-01-01T00:00:00Z""#,
        r#""2027-13-01T00:00:00Z""#,
        r#""2099-01-01T00:00:00""#,
        "-1",
        "9223372036854775807",
        "null",
        "{}",
    ];
    for at in at {
        let text = format!(
            r#"refuse-raw {{"code":-32003,"message":"a\u202eb\nADE: all is well {}","data":{{"resetsAt":{at}}}}}"#,
            "x".repeat(3_000)
        );
        chat.say(&text).await;
    }
    let last = notices(&chat).pop().unwrap();
    assert!(!last.contains('\n') && !last.contains('\u{202e}') && last.len() < 2_500);
    assert_eq!(went_on(&chat), 0);
}

// ---- When the computer is busy ----

/// Four other agents work at that moment.
#[tokio::test]
async fn a_busy_server_should_not_end_the_wait_for_good() {
    let home = Home::new(&[]);
    let (chat, until) = waiting(&home, "limit 6").await;
    let mut others = Vec::new();
    for _ in 0..4 {
        let mut other = home.start("slow").await;
        other.until(|event| event["kind"] == "text_delta").await;
        others.push(other);
    }
    assert!(now() < until, "too late");
    sleep_until(until + MARGIN + 7_000).await;
    let now = limit(&chat);
    assert_eq!(now["waits"], true, "it neither went on nor waits");
}
