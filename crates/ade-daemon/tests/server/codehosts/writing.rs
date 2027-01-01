//! Pull requests and comments at a pretend GitHub and GitLab. `docs/issues.md` is the contract.

use super::*;

fn change() -> Value {
    json!({
        "project": "acme/api", "from": "webhooks", "to": "main",
        "title": "Try a failed webhook again", "text": "Closes #311.", "draft": true,
    })
}

fn say(place: &Place, account: &Value, what: &str, body: &Value) -> Answer {
    let id = account["id"].as_str().unwrap();
    let path = format!("/code/accounts/{id}/{what}");
    place.server.try_post(&path, body)
}

fn github_item() -> Value {
    json!({
        "number": 12, "title": "Try a failed webhook again", "state": "open", "draft": true,
        "user": { "login": "octo-dev" }, "author_association": "OWNER", "head": { "ref": "webhooks" },
        "updated_at": "2026-01-02T10:00:00Z", "labels": [],
    })
}

fn gitlab_item() -> Value {
    json!({
        "iid": 12, "title": "Draft: Try a failed webhook again", "state": "opened", "draft": true,
        "author": { "username": "octo-dev", "id": 7 }, "updated_at": "2026-01-02T10:00:00Z",
        "labels": [], "references": { "full": "acme/web/shop!12" },
    })
}

#[tokio::test]
async fn a_request_and_comments_should_be_made_on_github() {
    let good = token("good");
    let host = github(&good);
    let place = Place::new(&host);
    let account = place.add(&of_github(&good));
    let project = json!({
        "full_name": "acme/api", "name": "api", "private": true, "archived": false,
        "default_branch": "main",
    });
    host.put("/repos/acme/api", reply(200, &project));
    let about = place.good(&account, "project?project=acme/api");
    assert_eq!(about["project"]["branch"], "main");
    assert_eq!(about["project"]["url"], "https://github.com/acme/api");

    host.put("POST /repos/acme/api/pulls", reply(201, &github_item()));
    let made = say(&place, &account, "change", &change());
    assert_eq!(made.status, 200, "{}", made.body);
    let made = made.json()["item"].clone();
    assert_eq!(
        (&made["url"], &made["kind"], &made["draft"]),
        (
            &json!("https://github.com/acme/api/pull/12"),
            &json!("change"),
            &json!(true)
        )
    );
    let sent = json!({
        "title": "Try a failed webhook again", "body": "Closes #311.", "head": "webhooks",
        "base": "main", "draft": true,
    });
    assert_eq!(
        host.posted(),
        [("/repos/acme/api/pulls".to_owned(), sent)],
        "once, and nothing else"
    );

    let comment = json!({
        "id": 77, "user": { "login": "octo-dev" }, "author_association": "OWNER", "body": "Done.",
        "created_at": "2026-01-02T10:00:00Z",
    });
    let (talk, thread) = (
        "/repos/acme/api/issues/12/comments",
        "/repos/acme/api/pulls/12/comments/5/replies",
    );
    for path in [talk, thread] {
        host.put(&format!("POST {path}"), reply(201, &comment));
    }
    for (to, path, id) in [
        (json!("c5"), thread, "c77"),
        (json!("a4"), talk, "a77"),
        (json!(null), talk, "a77"),
    ] {
        let body = json!({
            "project": "acme/api", "kind": "change", "number": 12, "thread": to, "text": "Done.",
        });
        let answer = say(&place, &account, "comment", &body);
        assert_eq!(answer.status, 200, "{}", answer.body);
        assert_eq!(answer.json()["comment"]["id"], id);
        let last = host.posted().pop().unwrap();
        assert_eq!(last, (path.to_owned(), json!({ "body": "Done." })));
    }
}

#[tokio::test]
async fn a_request_and_comments_should_be_made_on_gitlab() {
    let good = token("good");
    let (hub, host) = (github("x"), gitlab(&good));
    let place = Place::new(&hub);
    let account = place.add(&of_gitlab(&host, &good));
    let base = "/api/v4/projects/acme%2Fweb%2Fshop";
    let requests = format!("{base}/merge_requests");
    host.put(&format!("POST {requests}"), reply(201, &gitlab_item()));
    let mut wanted = change();
    wanted["project"] = "acme/web/shop".into();
    let made = say(&place, &account, "change", &wanted);
    assert_eq!(made.status, 200, "{}", made.body);
    assert_eq!(made.json()["item"]["number"], 12);
    let sent = json!({
        "title": "Draft: Try a failed webhook again", "description": "Closes #311.",
        "source_branch": "webhooks", "target_branch": "main",
    });
    assert_eq!(host.posted(), [(requests.clone(), sent)]);

    let note = json!({
        "id": 77, "author": { "username": "octo-dev", "id": 7 }, "body": "Done.",
        "created_at": "2026-01-02T10:00:00Z",
    });
    let thread = format!("{requests}/12/discussions/abc123/notes");
    let talk = format!("{requests}/12/notes");
    for path in [&thread, &talk] {
        host.put(&format!("POST {path}"), reply(201, &note));
    }
    let body = |thread: Value, text: &str| {
        json!({
            "project": "acme/web/shop", "kind": "change", "number": 12, "thread": thread,
            "text": text,
        })
    };
    for (to, path) in [(json!("abc123"), &thread), (json!(null), &talk)] {
        let answer = say(&place, &account, "comment", &body(to, "Done."));
        assert_eq!(answer.status, 200, "{}", answer.body);
        assert_eq!(answer.json()["comment"]["id"], "77");
        let last = host.posted().pop().unwrap();
        assert_eq!(last, (path.clone(), json!({ "body": "Done." })));
    }

    // GitLab would do what such a line says.
    let before = host.posted().len();
    let answer = say(
        &place,
        &account,
        "comment",
        &body(json!(null), "Done.\n/merge"),
    );
    assert_eq!(answer.status, 400);
    assert!(answer.body.contains("/merge"), "{}", answer.body);
    wanted["text"] = "/approve".into();
    assert_eq!(say(&place, &account, "change", &wanted).status, 400);
    assert_eq!(host.posted().len(), before);
}

#[tokio::test]
async fn nothing_should_be_sent_twice() {
    let good = token("good");
    let host = github(&good);
    let place = Place::new(&host);
    let account = place.add(&of_github(&good));
    let path = "POST /repos/acme/api/pulls";
    let code = |reply: Reply| {
        host.put(path, reply);
        let before = host.posted().len();
        let answer = say(&place, &account, "change", &change());
        assert_eq!(host.posted().len(), before + 1, "{}", answer.body);
        answer.json()["code"].as_str().unwrap().to_owned()
    };
    let hangs_up = Reply {
        status: 0,
        ..reply(200, &json!({}))
    };
    assert_eq!(code(hangs_up), "unsure");
    assert_eq!(code(reply(502, &json!({}))), "unsure");
    assert_eq!(code(reply(201, &json!({ "odd": true }))), "unsure");
    let twice = json!({ "message": "A pull request already exists" });
    assert_eq!(code(reply(422, &twice)), "refused");
    assert_eq!(code(reply(409, &twice)), "refused");
    assert_eq!(code(reply(403, &twice)), "no_rights");
    assert_eq!(code(reply(404, &twice)), "not_found");

    // Nobody is there.
    drop(place);
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let origin = format!("http://localhost:{port}");
    let inner = Arc::clone(&host.inner);
    let once = std::thread::spawn(move || inner.serve(listener.accept().unwrap().0));
    let place = Place::with(&["--code-test", &origin]);
    let account = place.add(&of_github(&good));
    once.join().unwrap();
    let answer = say(&place, &account, "change", &change());
    assert_eq!(answer.json()["code"], "unreachable", "{}", answer.body);
}

#[tokio::test]
async fn what_makes_no_sense_should_not_be_sent() {
    let good = token("good");
    let host = github(&good);
    let place = Place::new(&host);
    let account = place.add(&of_github(&good));
    for (name, value) in [
        ("title", json!(" ")),
        ("title", json!("a\nb")),
        ("title", json!("x".repeat(256))),
        ("text", json!("x".repeat(60_001))),
        ("from", json!("main")),
        ("to", json!("")),
        ("project", json!("../user")),
    ] {
        let mut wanted = change();
        wanted[name] = value;
        let answer = say(&place, &account, "change", &wanted);
        let status = if name == "project" { 404 } else { 400 };
        assert_eq!(answer.status, status, "{name}: {}", answer.body);
    }
    for (name, value) in [
        ("text", json!(" ")),
        ("thread", json!("c5/../../..")),
        ("thread", json!("")),
        ("project", json!("acme")),
    ] {
        let mut wanted = json!({
            "project": "acme/api", "kind": "issue", "number": 1, "thread": null, "text": "a",
        });
        wanted[name] = value;
        let answer = say(&place, &account, "comment", &wanted);
        let status = if name == "project" { 404 } else { 400 };
        assert_eq!(answer.status, status, "{name}: {}", answer.body);
    }
    assert!(host.posted().is_empty());
}

#[tokio::test]
async fn glab_should_send_it_in_the_place_of_a_request() {
    let hub = github("x");
    let place = Place::new(&hub);
    let home = place.folder.path().to_str().unwrap();
    let item = gitlab_item().to_string();
    let script = format!(
        "case \"$6 $7\" in\n\
         'GET --') printf 'HTTP/2.0 200 OK\\nX-A: b\\r\\n\\r\\n{{\"username\":\"octo-dev\"}}';;\n\
         'POST --header') echo \"$@\" >> {home}/asked; while read -r line || [ \"$line\" ]; do \
         printf '%s' \"$line\" >> {home}/body; line=; done\n\
         [ -e {home}/silent ] && exit 1\n\
         printf 'HTTP/2.0 201 Created\\nX-A: b\\r\\n\\r\\n%s' '{item}';;\n\
         esac\n"
    );
    place.program("glab", &script);
    let account = place.add(&json!({
        "kind": "gitlab", "address": "https://git.acme.dev", "how": "program",
    }));
    let mut wanted = change();
    wanted["project"] = "acme/web/shop".into();
    let long = "é".repeat(50_000);
    wanted["text"] = long.clone().into();
    let made = say(&place, &account, "change", &wanted);
    assert_eq!(made.status, 200, "{}", made.body);
    let asked = std::fs::read_to_string(format!("{home}/asked")).unwrap();
    assert_eq!(
        asked.trim(),
        "api --hostname git.acme.dev --include --method POST --header \
         Content-Type: application/json --input - -- projects/acme%2Fweb%2Fshop/merge_requests"
    );
    let body = std::fs::read_to_string(format!("{home}/body")).unwrap();
    let body: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(body["description"], long);

    std::fs::write(format!("{home}/silent"), "").unwrap();
    let answer = say(&place, &account, "change", &wanted);
    assert_eq!(answer.json()["code"], "unsure", "{}", answer.body);
}

#[tokio::test]
async fn nobody_else_should_send_anything() {
    let good = token("good");
    let hub = github(&good);
    let two = Two::new(true, &["--code-test", &hub.origin()]);
    let server = &two.near.server;
    let account = server.post("/code/accounts", &of_github(&good)).json()["account"].clone();
    let id = account["id"].as_str().unwrap();
    let pass = server
        .post(&format!("/servers/{}/pass", two.id), &json!({}))
        .json();
    let pass = format!("Bearer {}", pass["pass"].as_str().unwrap());
    let machine = two.far.server.ready["machinePort"].as_u64().unwrap() as u16;
    for what in ["change", "comment"] {
        let path = format!("/code/accounts/{id}/{what}");
        let status = two.phone.post(&path, &change()).status;
        assert!(matches!(status, 401 | 404 | 405), "a phone: {status}");
        let headers = [
            ("Authorization", &*pass),
            ("Content-Type", "application/json"),
        ];
        let far = raw(machine, "POST", &path, &headers, &change().to_string());
        assert_eq!(far.status, 404, "another computer");
    }
    assert!(hub.posted().is_empty());
}
