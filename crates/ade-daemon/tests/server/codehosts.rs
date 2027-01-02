//! Accounts at GitHub and GitLab, against pretend ones. `docs/github-gitlab.md` is the contract.

mod attacks;
mod starting;
mod watching;
mod writing;

use std::collections::HashMap;
use std::ffi::OsString;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use serde_json::{Value, json};

use crate::agents::Home;
use crate::phone_far::{Two, allow};
use crate::support::{Answer, PATIENCE, Server, Socket, TOKEN, folder_contains, raw};

/// Put together here, so that it looks like no real one in this file.
fn token(name: &str) -> String {
    ["ghp", name, "0123456789abcdef"].join("_")
}

// ---- A pretend code host ----

#[derive(Clone)]
struct Reply {
    /// With 0, it hangs up without an answer.
    status: u16,
    headers: Vec<(&'static str, String)>,
    body: String,
    /// How long it takes.
    wait: Duration,
}

fn reply(status: u16, body: &Value) -> Reply {
    Reply {
        status,
        headers: Vec::new(),
        body: body.to_string(),
        wait: Duration::ZERO,
    }
}

impl Reply {
    fn with(mut self, name: &'static str, value: &str) -> Self {
        self.headers.push((name, value.to_owned()));
        self
    }

    /// The address in here leads somewhere else, and must not be used.
    fn with_next(self) -> Self {
        let link = "<http://localhost:1/?page=99>; rel=\"next\"";
        self.with("link", link)
    }
}

struct Inner {
    replies: Mutex<HashMap<String, Reply>>,
    /// What came in `Authorization`, each time.
    asked: Mutex<Vec<String>>,
    tokens: Mutex<Vec<String>>,
    /// The path and the body of everything that should be made here.
    posted: Mutex<Vec<(String, Value)>>,
    now: AtomicUsize,
    most: AtomicUsize,
}

/// Answers each path with what was put there. It repeats the token in every error.
#[derive(Clone)]
struct Pretend {
    port: u16,
    inner: Arc<Inner>,
}

impl Pretend {
    fn start() -> Self {
        Self::start_with(None)
    }

    fn start_with(tls: Option<Arc<rustls::ServerConfig>>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let pretend = Self {
            port: listener.local_addr().unwrap().port(),
            inner: Arc::new(Inner {
                replies: Mutex::default(),
                asked: Mutex::default(),
                tokens: Mutex::default(),
                posted: Mutex::default(),
                now: AtomicUsize::new(0),
                most: AtomicUsize::new(0),
            }),
        };
        let inner = Arc::clone(&pretend.inner);
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let (inner, tls, stream) = (Arc::clone(&inner), tls.clone(), stream.unwrap());
                std::thread::spawn(move || match tls {
                    None => inner.serve(stream),
                    Some(tls) => {
                        let tls = rustls::ServerConnection::new(tls).unwrap();
                        inner.serve(rustls::StreamOwned::new(tls, stream));
                    }
                });
            }
        });
        pretend
    }

    fn origin(&self) -> String {
        format!("http://localhost:{}", self.port)
    }

    fn put(&self, path: &str, reply: Reply) {
        let mut replies = self.inner.replies.lock().unwrap();
        replies.insert(path.to_owned(), reply);
    }

    fn lets_in(&self, token: &str) {
        self.inner.tokens.lock().unwrap().push(token.to_owned());
    }

    fn throws_out(&self) {
        self.inner.tokens.lock().unwrap().clear();
    }

    fn asked(&self) -> usize {
        self.inner.asked.lock().unwrap().len()
    }

    fn posted(&self) -> Vec<(String, Value)> {
        self.inner.posted.lock().unwrap().clone()
    }

    /// Everything that came with a question.
    fn heard(&self) -> Vec<String> {
        self.inner.asked.lock().unwrap().clone()
    }
}

impl Inner {
    fn serve(&self, stream: impl Read + Write) {
        let mut stream = BufReader::new(stream);
        let mut head = String::new();
        while !head.ends_with("\r\n\r\n") {
            if !matches!(stream.read_line(&mut head), Ok(1..)) {
                return;
            }
        }
        let mut path = head.split(' ').nth(1).unwrap().to_owned();
        // Only less comes with it, and nobody needs that here.
        if let Some(since) = path.find("&since=") {
            path.truncate(since);
        }
        let header = |name: &str| {
            let mut lines = head.lines().filter_map(|line| line.split_once(": "));
            let found = lines.find(|(one, _)| one.eq_ignore_ascii_case(name));
            found.map(|(_, value)| value.to_owned()).unwrap_or_default()
        };
        if head.starts_with("POST ") {
            assert_eq!(header("content-type"), "application/json");
            let mut body = vec![0; header("content-length").parse().unwrap()];
            stream.read_exact(&mut body).unwrap();
            let body = serde_json::from_slice(&body).unwrap();
            self.posted.lock().unwrap().push((path.clone(), body));
            path.insert_str(0, "POST ");
        } else {
            assert!(head.starts_with("GET "), "{head}");
        }
        assert_eq!(header("user-agent"), "ade");
        let with = header("authorization");
        self.asked.lock().unwrap().push(with.clone());
        let now = self.now.fetch_add(1, Ordering::SeqCst) + 1;
        self.most.fetch_max(now, Ordering::SeqCst);
        let known = with.strip_prefix("Bearer ").is_some_and(|token| {
            let tokens = self.tokens.lock().unwrap();
            tokens.iter().any(|one| one == token)
        });
        let said = json!({ "message": format!("no: {with}") });
        let found = self.replies.lock().unwrap().get(&path).cloned();
        let reply = match found {
            _ if !known => reply(401, &said).with("x-repeated", &with),
            Some(reply) => reply,
            None => reply(404, &said),
        };
        std::thread::sleep(reply.wait);
        self.now.fetch_sub(1, Ordering::SeqCst);
        if reply.status == 0 {
            return;
        }
        let mut answer = format!("HTTP/1.1 {} x\r\nconnection: close\r\n", reply.status);
        for (name, value) in &reply.headers {
            answer.push_str(&format!("{name}: {value}\r\n"));
        }
        answer.push_str(&format!("content-length: {}\r\n\r\n", reply.body.len()));
        answer.push_str(&reply.body);
        let _ = stream.get_mut().write_all(answer.as_bytes());
        let _ = stream.get_mut().flush();
    }
}

/// A GitHub where `octo-dev` is signed in with this token.
fn github(token: &str) -> Pretend {
    let host = Pretend::start();
    host.lets_in(token);
    let user = json!({ "login": "octo-dev", "name": "Octo Dev" });
    let ends = "2030-01-02 10:00:00 UTC";
    host.put(
        "/user",
        reply(200, &user)
            .with("x-oauth-scopes", "repo, read:org")
            .with("github-authentication-token-expiration", ends),
    );
    host
}

/// A GitLab where `octo-dev` is signed in with this token.
fn gitlab(token: &str) -> Pretend {
    let host = Pretend::start();
    fill_gitlab(&host, token);
    host
}

fn fill_gitlab(host: &Pretend, token: &str) {
    host.lets_in(token);
    let user = json!({ "username": "octo-dev", "name": "Octo Dev", "id": 7 });
    host.put("/api/v4/user", reply(200, &user));
    let about = json!({
        "scopes": ["read_api", "granular"], "expires_at": "2030-01-02",
        "granular_scopes": [{ "permissions": ["read_job"] }],
    });
    let path = "/api/v4/personal_access_tokens/self";
    host.put(path, reply(200, &about));
}

// ---- ADE ----

/// A server, its data, and pretend programs in its `PATH`.
struct Place {
    folder: tempfile::TempDir,
    server: Server,
    flags: Vec<String>,
}

impl Place {
    fn new(github: &Pretend) -> Self {
        Self::with(&["--code-test", &github.origin()])
    }

    fn with(flags: &[&str]) -> Self {
        let folder = tempfile::tempdir().unwrap();
        std::fs::create_dir(folder.path().join("bin")).unwrap();
        let flags: Vec<_> = flags.iter().map(|flag| (*flag).to_owned()).collect();
        let server = Self::serve(folder.path(), &flags);
        Self {
            folder,
            server,
            flags,
        }
    }

    fn serve(folder: &Path, flags: &[String]) -> Server {
        let mut path = folder.join("bin").into_os_string();
        // Without the real `gh` and `glab`, which someone can have here.
        path.push(":/usr/bin-of-nobody");
        let logs = std::fs::File::options()
            .create(true)
            .append(true)
            .open(folder.join("logs"))
            .unwrap();
        let flags: Vec<_> = flags.iter().map(String::as_str).collect();
        let variables: [(&str, OsString); 1] = [("PATH", path)];
        Server::start_as(folder, &flags, Some(TOKEN), logs.into(), &variables)
    }

    fn restart(&mut self) {
        let _ = self.server.child.kill();
        let _ = self.server.child.wait();
        self.server = Self::serve(self.folder.path(), &self.flags);
    }

    fn program(&self, name: &str, text: &str) {
        let file = self.folder.path().join("bin").join(name);
        // Written next to it, because one that runs can't be changed.
        let new = file.with_extension("new");
        std::fs::write(&new, format!("#!/bin/sh\n{text}")).unwrap();
        std::fs::set_permissions(&new, PermissionsExt::from_mode(0o755)).unwrap();
        std::fs::rename(new, file).unwrap();
    }

    fn add(&self, body: &Value) -> Value {
        self.server.post("/code/accounts", body).json()["account"].clone()
    }

    fn accounts(&self) -> Vec<Value> {
        let all = self.server.get("/code/accounts").json();
        all["accounts"].as_array().unwrap().clone()
    }

    fn ask(&self, account: &Value, rest: &str) -> Answer {
        let id = account["id"].as_str().unwrap();
        self.server.get(&format!("/code/accounts/{id}/{rest}"))
    }

    fn good(&self, account: &Value, rest: &str) -> Value {
        let answer = self.ask(account, rest);
        assert_eq!(answer.status, 200, "{rest}: {}", answer.body);
        answer.json()
    }

    /// The code of an error.
    fn wrong(&self, account: &Value, rest: &str) -> String {
        let answer = self.ask(account, rest);
        assert!(answer.status >= 400, "{}", answer.body);
        answer.json()["code"].as_str().unwrap().to_owned()
    }
}

fn of_github(token: &str) -> Value {
    json!({ "kind": "github", "address": "https://github.com", "how": "token", "token": token })
}

fn of_gitlab(host: &Pretend, token: &str) -> Value {
    json!({ "kind": "gitlab", "address": host.origin(), "how": "token", "token": token })
}

const ENDS: i64 = 1_893_578_400_000;

#[tokio::test]
async fn an_account_should_be_checked_saved_renewed_and_removed() {
    let old = token("old");
    let host = github(&old);
    let mut place = Place::new(&host);
    let mut app = place.server.connect().await;
    assert!(place.accounts().is_empty());

    let wanted = of_github(&old);
    let checked = place.server.post("/code/check", &wanted).json();
    let about = json!({
        "login": "octo-dev", "name": "Octo Dev", "rights": ["repo", "read:org"], "endsAt": ENDS,
    });
    assert_eq!(checked, json!({ "account": about }));
    assert!(place.accounts().is_empty(), "a check saves nothing");

    let added = place.add(&wanted);
    app.next_of("code").await;
    let (id, at) = (added["id"].clone(), added["addedAt"].clone());
    let all = json!({
        "id": id, "addedAt": at, "kind": "github", "address": "https://github.com",
        "login": "octo-dev", "name": "Octo Dev", "givenName": null, "how": "token",
        "rights": ["repo", "read:org"],
        "endsAt": ENDS, "state": "ok", "limitedUntil": null, "certificate": false,
    });
    assert_eq!(added, all);
    let again = place.server.try_post("/code/accounts", &wanted);
    assert_eq!(again.status, 409, "{}", again.body);

    place.restart();
    assert_eq!(place.accounts(), [all]);
    host.put(
        "/user/repos?sort=pushed&per_page=50&page=1",
        reply(200, &json!([])),
    );
    place.good(&added, "projects");

    // The code host throws the token out.
    host.throws_out();
    assert_eq!(place.wrong(&added, "projects"), "ended");
    assert_eq!(place.accounts()[0]["state"], "ended");
    let before = host.asked();
    assert_eq!(place.wrong(&added, "projects"), "ended");
    assert_eq!(
        host.asked(),
        before,
        "nobody is asked with a token that ended"
    );

    let (new, other) = (token("new"), token("other"));
    let renew = format!("/code/accounts/{}/renew", id.as_str().unwrap());
    let say = |token: &str| place.server.try_post(&renew, &json!({ "token": token }));
    assert_eq!(say(&new).json()["code"], "ended");
    host.lets_in(&new);
    let answer = say(&new);
    assert_eq!(answer.json()["account"]["state"], "ok", "{}", answer.body);
    place.good(&added, "projects");
    assert_eq!(host.heard().last().unwrap(), &format!("Bearer {new}"));
    host.put("/user", reply(200, &json!({ "login": "someone-else" })));
    host.lets_in(&other);
    assert_eq!(say(&other).status, 400, "another account");
    place.good(&added, "projects");
    assert_eq!(host.heard().last().unwrap(), &format!("Bearer {new}"));

    let remove = format!("/code/accounts/{}/remove", id.as_str().unwrap());
    place.server.post(&remove, &json!({}));
    assert!(place.accounts().is_empty());
    assert_eq!(place.server.try_post(&remove, &json!({})).status, 404);
    assert_eq!(place.ask(&added, "projects").status, 404);
    for token in [old, new, other] {
        assert!(!folder_contains(place.folder.path(), &token));
    }
}

#[tokio::test]
async fn an_account_should_keep_the_name_that_the_user_gave_it() {
    let (good, new) = (token("good"), token("new"));
    let host = github(&good);
    let mut place = Place::new(&host);
    let mut wanted = of_github(&good);
    wanted["givenName"] = "a\nb".into();
    let answer = place.server.try_post("/code/accounts", &wanted);
    assert_eq!(answer.status, 400, "{}", answer.body);
    wanted["givenName"] = " Work ".into();
    let account = place.add(&wanted);
    assert_eq!(account["givenName"], "Work");

    let id = account["id"].as_str().unwrap();
    let path = format!("/code/accounts/{id}/name");
    let call = |place: &Place, name: &str| {
        let answer = place.server.try_post(&path, &json!({ "name": name }));
        answer.status
    };
    assert_eq!(call(&place, &"x".repeat(61)), 400);
    let mut app = place.server.connect().await;
    assert_eq!(call(&place, "Acme"), 200);
    app.next_of("code").await;
    place.restart();
    assert_eq!(place.accounts()[0]["givenName"], "Acme");

    // A new token changes nothing about it.
    host.lets_in(&new);
    let renew = format!("/code/accounts/{id}/renew");
    let answer = place.server.post(&renew, &json!({ "token": new })).json();
    assert_eq!(answer["account"]["givenName"], "Acme");
    assert_eq!(call(&place, " "), 200);
    assert_eq!(place.accounts()[0]["givenName"], Value::Null);
    place
        .server
        .post(&format!("/code/accounts/{id}/remove"), &json!({}));
    assert_eq!(call(&place, "Work"), 404);
}

#[tokio::test]
async fn what_is_no_account_should_be_refused() {
    let good = token("good");
    let host = github(&good);
    let place = Place::new(&host);
    for (change, value) in [
        ("token", json!("")),
        ("token", json!(null)),
        ("token", json!("with a space")),
        ("token", json!("line\r\nX: y")),
        ("token", json!("x".repeat(501))),
        ("address", json!("https://github.acme.dev")),
        ("kind", json!("bitbucket")),
        ("how", json!("browser")),
        ("certificate", json!("-----BEGIN CERTIFICATE-----")),
    ] {
        let mut wanted = of_github(&good);
        wanted[change] = value;
        for path in ["/code/check", "/code/accounts"] {
            let answer = place.server.try_post(path, &wanted);
            assert_eq!(answer.status, 400, "{change}: {}", answer.body);
            assert!(!answer.body.contains("with a space"), "{}", answer.body);
        }
    }
    for address in [
        "http://gitlab.example",
        "https://a@gitlab.example",
        "https://g/?x",
    ] {
        let mut wanted = of_gitlab(&host, &good);
        wanted["address"] = address.into();
        let answer = place.server.try_post("/code/check", &wanted);
        assert_eq!(answer.status, 400, "{address}");
    }
    assert_eq!(host.asked(), 0, "and nobody was asked");
}

/// An address without encryption is only for these tests.
#[tokio::test]
async fn nothing_should_go_out_without_encryption() {
    let good = token("good");
    let host = gitlab(&good);
    let place = Place::with(&[]);
    let answer = place
        .server
        .try_post("/code/check", &of_gitlab(&host, &good));
    assert_eq!(answer.status, 400);
    assert_eq!(host.asked(), 0);
}

// ---- Reading GitHub ----

fn pull(number: u64) -> Value {
    json!({
        "number": number, "title": format!("Change {number}"), "state": "open", "draft": false,
        "user": { "login": "mona" }, "author_association": "CONTRIBUTOR",
        "created_at": "2030-01-01T10:00:00Z", "updated_at": "2030-01-02T10:00:00Z", "labels": [{ "name": "bug" }],
        "head": { "ref": "fix", "sha": "a".repeat(40), "repo": { "full_name": "mona/api" } },
        "base": { "ref": "main", "repo": { "full_name": "acme/api" } },
        "html_url": "https://evil.example/", "merged_at": null,
    })
}

#[tokio::test]
async fn github_should_be_read_page_by_page() {
    let good = token("good");
    let host = github(&good);
    let place = Place::new(&host);
    let account = place.add(&of_github(&good));

    let repo = json!({
        "full_name": "acme/api", "name": "api", "private": true, "archived": false,
        "default_branch": "main", "html_url": "https://evil.example/",
    });
    let page = |number| format!("/user/repos?sort=pushed&per_page=50&page={number}");
    host.put(&page(1), reply(200, &json!([repo])).with_next());
    host.put(&page(2), reply(200, &json!([])));
    let project = json!({
        "path": "acme/api", "name": "api", "url": "https://github.com/acme/api",
        "private": true, "archived": false, "branch": "main",
    });
    let first = place.good(&account, "projects");
    assert_eq!(first, json!({ "projects": [project], "next": "2" }));
    let second = place.good(&account, "projects?page=2");
    assert_eq!(second, json!({ "projects": [], "next": null }));

    let item = json!({
        "kind": "change", "project": "acme/api", "number": 12,
        "url": "https://github.com/acme/api/pull/12", "title": "Change 12", "state": "open",
        "draft": false, "author": { "login": "mona", "trust": "outside" },
        "createdAt": ENDS - 86_400_000, "updatedAt": ENDS, "labels": ["bug"], "comments": null,
    });
    let path = "/repos/acme/api/pulls?state=open&sort=updated&direction=desc&per_page=50&page=1";
    host.put(path, reply(200, &json!([pull(12)])));
    let pulls = place.good(&account, "items?project=acme/api&kind=change");
    assert_eq!(pulls, json!({ "items": [item], "next": null }));

    // The list of issues has the pull requests too.
    let mut issue = pull(13);
    for gone in ["head", "base"] {
        issue.as_object_mut().unwrap().remove(gone);
    }
    issue["author_association"] = "MEMBER".into();
    issue["comments"] = 3.into();
    let mut other = issue.clone();
    other["pull_request"] = json!({ "merged_at": null });
    other["number"] = 12.into();
    let path = "/repos/acme/api/issues?state=open&sort=updated&direction=desc&per_page=50&page=1";
    host.put(path, reply(200, &json!([issue, other])));
    let issues = place.good(&account, "items?project=acme/api&kind=issue");
    assert_eq!(issues["items"].as_array().unwrap().len(), 1);
    assert_eq!(
        issues["items"][0]["url"],
        "https://github.com/acme/api/issues/13"
    );
    assert_eq!(issues["items"][0]["author"]["trust"], "inside");
    assert_eq!(issues["items"][0]["comments"], 3);

    for (list, words) in [
        (
            "review",
            "is:pr+is:open+archived:false+review-requested:@me",
        ),
        ("created", "is:pr+is:open+archived:false+author:@me"),
        ("assigned", "is:issue+is:open+archived:false+assignee:@me"),
    ] {
        let path = format!("/search/issues?q={words}&sort=updated&per_page=50&page=1");
        other["repository_url"] = "https://api.github.com/repos/acme/shop".into();
        host.put(&path, reply(200, &json!({ "items": [other] })));
        let found = place.good(&account, &format!("items?list={list}"));
        assert_eq!(found["items"][0]["project"], "acme/shop", "{list}");
        assert_eq!(found["items"][0]["kind"], "change");
    }
    // A place in an answer can't lead somewhere else.
    other["repository_url"] = "https://api.github.com/repos/../../x?".into();
    let path =
        "/search/issues?q=is:pr+is:open+archived:false+author:@me&sort=updated&per_page=50&page=1";
    host.put(path, reply(200, &json!({ "items": [other] })));
    assert_eq!(place.wrong(&account, "items?list=created"), "strange");
}

#[tokio::test]
async fn a_pull_request_should_be_read_with_everything_around_it() {
    let good = token("good");
    let host = github(&good);
    let place = Place::new(&host);
    let account = place.add(&of_github(&good));
    let one = "project=acme/api&kind=change&number=12";

    let mut full = pull(12);
    full["body"] = "Hello <!-- hidden --> \u{202e}there".into();
    full["mergeable"] = true.into();
    full["mergeable_state"] = "blocked".into();
    full["additions"] = 10.into();
    full["deletions"] = 2.into();
    full["changed_files"] = 3.into();
    host.put("/repos/acme/api/pulls/12", reply(200, &full));
    let review = |login: &str, state: &str| {
        json!({
            "id": 5, "user": { "login": login }, "state": state, "body": "",
            "author_association": "MEMBER", "submitted_at": "2030-01-02T10:00:00Z",
        })
    };
    let reviews = json!([
        review("ann", "CHANGES_REQUESTED"),
        review("ann", "APPROVED"),
        review("ben", "APPROVED"),
        review("ben", "DISMISSED"),
        review("cat", "CHANGES_REQUESTED"),
        review("cat", "COMMENTED"),
    ]);
    let path = "/repos/acme/api/pulls/12/reviews?per_page=100";
    host.put(path, reply(200, &reviews));
    let detail = place.good(&account, &format!("item?{one}"))["item"].clone();
    assert_eq!(detail["text"], full["body"], "hidden text stays in it");
    assert_eq!(
        detail["change"],
        json!({
            "from": "fix", "to": "main", "commit": "a".repeat(40), "fork": true,
            "added": 10, "removed": 2, "files": 3, "merge": "blocked", "reason": null,
            "approvals": { "by": ["ann"], "wanted": null, "changes": ["cat"] },
        })
    );
    // An issue has the same numbers, and is something else.
    host.put(
        "/repos/acme/api/issues/12",
        reply(200, &json!({ "pull_request": {} })),
    );
    let as_issue = "item?project=acme/api&kind=issue&number=12";
    assert_eq!(place.wrong(&account, as_issue), "not_found");

    // Three lists, one after the other.
    let comment = |id: u64, more: Value| {
        let mut one = json!({
            "id": id, "user": null, "body": "text", "author_association": "NONE",
            "created_at": "2030-01-02T10:00:00Z", "submitted_at": "2030-01-02T10:00:00Z",
        });
        one.as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        one
    };
    let at = |what: &str, page: u32| format!("/repos/acme/api/{what}?per_page=50&page={page}");
    let (talk, reviews, lines) = (
        "issues/12/comments",
        "pulls/12/reviews",
        "pulls/12/comments",
    );
    let list = |one: Value| reply(200, &json!([one]));
    host.put(&at(talk, 1), list(comment(1, json!({}))).with_next());
    host.put(&at(talk, 2), list(comment(2, json!({}))));
    host.put(
        &at(reviews, 1),
        reply(
            200,
            &json!([comment(3, json!({ "body": "" })), comment(4, json!({}))]),
        ),
    );
    let on_line = json!({
        "path": "src/a.rs", "line": 7, "in_reply_to_id": 5, "original_start_line": 6,
        "diff_hunk": "@@ -5,3 +5,3 @@ fn main() {\n five\n six\n-seven\n+seven!",
    });
    host.put(&at(lines, 1), list(comment(6, on_line)));
    let mut next = Some("1".to_owned());
    let mut all = Vec::new();
    while let Some(page) = next {
        let answer = place.good(&account, &format!("comments?{one}&page={page}"));
        all.extend(answer["comments"].as_array().unwrap().clone());
        next = answer["next"].as_str().map(str::to_owned);
    }
    let ids: Vec<_> = all.iter().map(|one| one["id"].as_str().unwrap()).collect();
    assert_eq!(ids, ["a1", "a2", "b4", "c6"]);
    assert_eq!(
        all[0]["author"],
        json!({ "login": "ghost", "trust": "outside" })
    );
    let last = &all[3];
    assert_eq!(
        (&last["path"], &last["line"], &last["thread"]),
        (&json!("src/a.rs"), &json!(7), &json!("c5"))
    );
    assert_eq!(all[0]["code"], json!([]));
    assert_eq!(
        last["code"],
        json!([
            { "kind": "same", "old": 5, "new": 5, "text": "five" },
            { "kind": "same", "old": 6, "new": 6, "text": "six" },
            { "kind": "removed", "old": 7, "new": null, "text": "seven" },
            { "kind": "added", "old": null, "new": 7, "text": "seven!" },
        ])
    );
}

#[tokio::test]
async fn checks_should_say_when_some_are_missing() {
    let good = token("good");
    let host = github(&good);
    let place = Place::new(&host);
    let account = place.add(&of_github(&good));
    let commit = "b".repeat(40);
    let asked = format!("checks?project=acme/api&number=12&commit={commit}");
    let base = format!("/repos/acme/api/commits/{commit}");
    let run = |id: u64, status: &str, end: Value| {
        json!({
            "id": id, "name": format!("run {id}"), "status": status, "conclusion": end,
            "html_url": "https://github.com/acme/api/runs/1", "app": { "name": "Actions" },
            "started_at": "2030-01-02T10:00:00Z",
            "completed_at": if end.is_null() { end } else { json!("2030-01-02T10:02:04Z") },
            "output": { "title": null, "annotations_count": id },
        })
    };
    let runs = [
        run(1, "completed", json!("success")),
        run(2, "completed", json!("timed_out")),
        run(3, "in_progress", json!(null)),
        run(4, "queued", json!(null)),
        run(5, "completed", json!("skipped")),
    ];
    let status = json!({ "total_count": 1, "statuses": [{
        "id": 9, "context": "deploy", "state": "pending", "target_url": "javascript:alert(1)",
    }] });
    let path = format!("{base}/check-runs?per_page=100");
    host.put(
        &path,
        reply(200, &json!({ "total_count": 5, "check_runs": runs })),
    );
    host.put(&format!("{base}/status?per_page=100"), reply(200, &status));
    // What went wrong is in the notes of the check that failed. The one about the workflow is of less use.
    let note = |path: &str, title: &str, message: &str| json!({ "path": path, "annotation_level": "failure", "title": title, "message": message });
    let notes = [
        note(".github", "", "Process completed with exit code 1."),
        note("tests/login.spec.ts", "", "1 of 212 failed\nand more"),
    ];
    let notes_at = "/repos/acme/api/check-runs/2/annotations?per_page=20";
    host.put(notes_at, reply(200, &json!(notes)));
    let all = place.good(&account, &asked);
    let about = |one: &Value| json!([one["took"], one["says"], one["file"]]);
    let checks = all["checks"].as_array().unwrap();
    let all_about: Vec<_> = checks.iter().map(about).collect();
    assert_eq!(
        all_about,
        [
            json!([124_000, null, null]),
            json!([124_000, "1 of 212 failed", "tests/login.spec.ts"]),
            json!([null, null, null]),
            json!([null, null, null]),
            json!([124_000, null, null]),
            json!([null, null, null]),
        ]
    );
    host.put(notes_at, reply(200, &json!([notes[0]])));
    let only_job = place.good(&account, &asked)["checks"][1].clone();
    assert_eq!(
        about(&only_job),
        json!([124_000, "Process completed with exit code 1.", null])
    );
    host.put(notes_at, reply(403, &json!({})));
    let untold = place.good(&account, &asked)["checks"][1].clone();
    assert_eq!(about(&untold), json!([124_000, null, null]));
    let states: Vec<_> = all["checks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|one| one["state"].clone())
        .collect();
    assert_eq!(
        states,
        [
            "passed", "failed", "running", "waiting", "skipped", "running"
        ]
    );
    assert_eq!(
        all["checks"][5]["url"],
        json!(null),
        "no link that is not safe"
    );
    assert_eq!(all["partly"], false);
    host.put(
        &path,
        reply(200, &json!({ "total_count": 300, "check_runs": runs })),
    );
    assert_eq!(place.good(&account, &asked)["partly"], true);

    // A fine-grained token can't see them.
    host.put(&path, reply(403, &json!({})));
    let actions = format!("/repos/acme/api/actions/runs?head_sha={commit}&per_page=100");
    host.put(
        &actions,
        reply(
            200,
            &json!({ "workflow_runs": [run(1, "completed", json!("failure"))] }),
        ),
    );
    let all = place.good(&account, &asked);
    assert_eq!(
        (&all["checks"][0]["state"], &all["partly"]),
        (&json!("failed"), &json!(true))
    );
    for bad in ["main", "../../user", ""] {
        let path = format!("checks?project=acme/api&number=12&commit={bad}");
        assert_eq!(place.wrong(&account, &path), "not_found");
    }
}

// ---- Reading GitLab ----

#[tokio::test]
async fn gitlab_should_be_read_page_by_page() {
    let good = token("lab");
    let (hub, host) = (github("x"), gitlab(&good));
    let place = Place::new(&hub);
    let account = place.add(&of_gitlab(&host, &good));
    assert_eq!(
        account["rights"],
        json!(["granular", "read_api", "read_job"])
    );
    assert_eq!(account["address"], host.origin());

    let base = "/api/v4/projects/acme%2Fshop%2Fweb";
    let project = json!({
        "path_with_namespace": "acme/shop/web", "name": "web", "visibility": "internal",
        "archived": false, "default_branch": null, "web_url": "https://evil.example/",
    });
    let path = "/api/v4/projects?membership=true&order_by=last_activity_at&per_page=50&page=1";
    host.put(path, reply(200, &json!([project])).with_next());
    let found = place.good(&account, "projects");
    let url = format!("{}/acme/shop/web", host.origin());
    assert_eq!(found["projects"][0]["url"], url);
    assert_eq!(found["projects"][0]["private"], true);
    assert_eq!(found["next"], "2");

    let mut change = json!({
        "iid": 12, "references": { "full": "acme/shop/web!12" }, "title": "Change", "state": "opened",
        "draft": false, "author": { "id": 8, "username": "mona" }, "labels": ["bug"],
        "updated_at": "2030-01-02T10:00:00.000Z", "user_notes_count": 3, "description": "Hello",
        "source_branch": "fix", "target_branch": "main", "sha": "a".repeat(40),
        "source_project_id": 5, "target_project_id": 5, "changes_count": "1000+",
        "detailed_merge_status": "not_approved", "head_pipeline": { "id": 77, "project_id": 9 },
    });
    let end = "state=opened&order_by=updated_at&per_page=50&page=1";
    for (asked, path) in [
        (
            "items?list=review",
            "merge_requests?scope=all&reviewer_username=octo-dev&",
        ),
        ("items?list=created", "merge_requests?scope=created_by_me&"),
        ("items?list=assigned", "issues?scope=assigned_to_me&"),
        (
            "items?project=acme/shop/web&kind=change",
            "projects/acme%2Fshop%2Fweb/merge_requests?scope=all&",
        ),
    ] {
        host.put(
            &format!("/api/v4/{path}{end}"),
            reply(200, &json!([change])),
        );
        let found = place.good(&account, asked);
        assert_eq!(found["items"][0]["project"], "acme/shop/web", "{asked}");
        assert_eq!(found["items"][0]["author"]["trust"], "unknown");
    }

    let member = |id: u64, level: u64| json!({ "id": id, "access_level": level });
    let members = |ids: &str| format!("{base}/members/all?per_page=100{ids}");
    host.put(&format!("{base}/merge_requests/12"), reply(200, &change));
    host.put(
        &members("&user_ids%5B%5D=8"),
        reply(200, &json!([member(8, 20)])),
    );
    let approvals = json!({ "approved": true, "approved_by": [], "approvals_required": 1 });
    host.put(
        &format!("{base}/merge_requests/12/approvals"),
        reply(200, &approvals),
    );
    let one = "project=acme/shop/web&kind=change&number=12";
    let detail = place.good(&account, &format!("item?{one}"))["item"].clone();
    assert_eq!(detail["author"]["trust"], "outside", "a reporter");
    assert_eq!(detail["url"], format!("{url}/-/merge_requests/12"));
    assert_eq!(
        detail["change"],
        json!({
            "from": "fix", "to": "main", "commit": "a".repeat(40), "fork": false,
            "added": null, "removed": null, "files": null, "merge": "blocked",
            "reason": "not_approved",
            "approvals": { "by": [], "wanted": 1, "changes": [] },
        })
    );

    let note = |id: u64, by: u64, more: Value| {
        let mut one = json!({
            "id": id, "body": "text", "system": false, "author": { "id": by, "username": "mona" },
            "created_at": "2030-01-02T10:00:00Z", "resolvable": false,
        });
        one.as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        one
    };
    let on_line = json!({
        "resolvable": true, "resolved": true, "position": {
            "position_type": "text", "old_path": "a.rs", "new_path": "a.rs", "new_line": 7,
            "base_sha": "1", "start_sha": "2", "head_sha": "3",
        },
    });
    let threads = json!([
        { "id": "t1", "notes": [note(1, 8, json!({})), note(2, 8, json!({ "system": true }))] },
        { "id": "t2", "notes": [note(3, 9, on_line), note(4, 10, json!({}))] },
    ]);
    let path = format!("{base}/merge_requests/12/discussions?per_page=50&page=1");
    host.put(&path, reply(200, &threads));
    let ids = "&user_ids%5B%5D=8&user_ids%5B%5D=9&user_ids%5B%5D=10";
    host.put(
        &members(ids),
        reply(200, &json!([member(8, 20), member(9, 40)])),
    );
    let untold = place.good(&account, &format!("comments?{one}"))["comments"].clone();
    assert_eq!(untold[1]["code"], json!([]), "GitLab doesn't say them");
    // The lines are in the diff from when the comment was written, and not in the newest one.
    let version =
        |id: u64, head: &str| json!({ "id": id, "start_commit_sha": "2", "head_commit_sha": head });
    let versions = format!("{base}/merge_requests/12/versions");
    host.put(
        &format!("{versions}?per_page=100"),
        reply(200, &json!([version(72, "4"), version(71, "3")])),
    );
    let diff = json!({ "old_path": "a.rs", "new_path": "a.rs", "diff": "@@ -6,1 +6,2 @@\n six\n+seven\n" });
    host.put(
        &format!("{versions}/71"),
        reply(200, &json!({ "diffs": [diff] })),
    );
    let comments = place.good(&account, &format!("comments?{one}"))["comments"].clone();
    assert_eq!(
        comments[1]["code"],
        json!([
            { "kind": "same", "old": 6, "new": 6, "text": "six" },
            { "kind": "added", "old": null, "new": 7, "text": "seven" },
        ])
    );
    let trust: Vec<_> = comments
        .as_array()
        .unwrap()
        .iter()
        .map(|one| &one["author"]["trust"])
        .collect();
    assert_eq!(trust, ["outside", "inside", "outside"]);
    assert_eq!(
        (
            &comments[1]["path"],
            &comments[1]["line"],
            &comments[1]["resolved"],
            &comments[1]["thread"]
        ),
        (&json!("a.rs"), &json!(7), &json!(true), &json!("t2"))
    );
    assert_eq!(comments[0]["resolved"], json!(null));

    // The pipeline of a fork is in the project of the fork.
    let job = |status: &str, may_fail: bool| {
        json!({
            "id": 1, "name": "test", "status": status, "allow_failure": may_fail, "stage": "check",
            "web_url": "https://gitlab.example/job/1", "duration": 41.5,
            "finished_at": if status == "success" { json!("2030-01-02T10:00:00Z") } else { json!(null) },
            "failure_reason": if status == "failed" { json!("script_failure") } else { json!(null) },
        })
    };
    let jobs = json!([
        job("success", false),
        job("failed", false),
        job("failed", true),
        job("manual", false),
        job("created", false)
    ]);
    let path = "/api/v4/projects/9/pipelines/77/jobs?per_page=100";
    host.put(path, reply(200, &jobs));
    let checks = place.good(&account, "checks?project=acme/shop/web&number=12");
    let states: Vec<_> = checks["checks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|one| one["state"].clone())
        .collect();
    assert_eq!(
        states,
        ["passed", "failed", "warning", "skipped", "waiting"]
    );
    assert_eq!(checks["partly"], false);
    assert_eq!(checks["checks"][0]["took"], 41_500);
    assert_eq!(checks["checks"][0]["says"], json!(null));
    assert_eq!(checks["checks"][1]["says"], "script failure");
    assert_eq!(checks["checks"][1]["took"], json!(null));
    let suites = json!({ "test_suites": [
        { "build_ids": [1], "total_count": 212, "failed_count": 1, "error_count": 0 },
        { "build_ids": [2, 3], "total_count": 5, "failed_count": 5 },
    ] });
    host.put(
        "/api/v4/projects/9/pipelines/77/test_report_summary",
        reply(200, &suites),
    );
    let checks = place.good(&account, "checks?project=acme/shop/web&number=12");
    assert_eq!(checks["checks"][1]["says"], "1 of 212 failed");
    host.put(path, reply(403, &json!({})));
    let checks = place.good(&account, "checks?project=acme/shop/web&number=12");
    assert_eq!(checks, json!({ "checks": [], "partly": true }));
    change["head_pipeline"] = json!(null);
    host.put(&format!("{base}/merge_requests/12"), reply(200, &change));
    let checks = place.good(&account, "checks?project=acme/shop/web&number=12");
    assert_eq!(checks, json!({ "checks": [], "partly": false }));
}

/// An older GitLab doesn't know this question, and no one else says it.
#[tokio::test]
async fn unknown_rights_should_not_be_guessed() {
    let good = token("lab");
    let (hub, host) = (github(&good), gitlab(&good));
    let place = Place::new(&hub);
    host.put(
        "/api/v4/personal_access_tokens/self",
        reply(404, &json!({})),
    );
    let account = place.add(&of_gitlab(&host, &good));
    assert_eq!(
        (&account["rights"], &account["endsAt"]),
        (&json!(null), &json!(null))
    );
    hub.put(
        "/user",
        reply(200, &json!({ "login": "octo-dev", "name": null })),
    );
    let account = place.add(&of_github(&good));
    assert_eq!(
        (&account["rights"], &account["name"]),
        (&json!(null), &json!("octo-dev"))
    );
}

// ---- When something is wrong ----

#[tokio::test]
async fn every_problem_should_have_its_code_and_plain_words() {
    let good = token("good");
    let host = github(&good);
    let place = Place::new(&host);
    let account = place.add(&of_github(&good));
    let path = "/user/repos?sort=pushed&per_page=50&page=1";
    let repeated = json!({ "message": format!("Bearer {good}") });
    let elsewhere = github(&good);
    let elsewhere_at = format!("{}/user", elsewhere.origin());
    let page = Reply {
        body: "<html>Sign in</html>".to_owned(),
        ..reply(200, &json!(null))
    };
    let large = Reply {
        body: format!("\"{}\"", "x".repeat(8 * 1024 * 1024)),
        ..page.clone()
    };
    let slow = Reply {
        wait: Duration::from_secs(5),
        ..reply(200, &json!([]))
    };
    for (reply, code) in [
        (reply(403, &repeated), "no_rights"),
        (reply(404, &repeated), "not_found"),
        (reply(500, &repeated), "unreachable"),
        (reply(422, &repeated), "strange"),
        (
            reply(302, &repeated).with("location", &elsewhere_at),
            "strange",
        ),
        (reply(200, &json!({ "a": 1 })), "strange"),
        (reply(200, &json!([{}])), "strange"),
        (page, "strange"),
        (large, "strange"),
        (slow, "unreachable"),
    ] {
        host.put(path, reply.clone());
        let answer = place.ask(&account, "projects");
        assert_eq!(answer.json()["code"], code, "{}", reply.status);
        assert!(!answer.body.contains(&good));
        assert_eq!(place.accounts()[0]["state"], "ok", "{code}");
    }
    assert_eq!(elsewhere.asked(), 0, "a redirect is not followed");
    assert!(!folder_contains(place.folder.path(), &good));
    for bad in [
        "projects?page=0",
        "projects?page=x",
        "projects?page=b1",
        "items?project=../..&kind=issue",
        "items?project=a/b/c&kind=issue",
    ] {
        assert_eq!(place.wrong(&account, bad), "not_found", "{bad}");
    }
    assert_eq!(
        place.ask(&account, "items?list=created&project=a/b").status,
        400
    );
}

#[tokio::test]
async fn a_code_host_that_asks_to_wait_should_be_left_alone() {
    let good = token("good");
    let host = github(&good);
    let mut place = Place::new(&host);
    let account = place.add(&of_github(&good));
    let mut app = place.server.connect().await;
    let path = "/user/repos?sort=pushed&per_page=50&page=1";
    host.put(path, reply(429, &json!({})).with("retry-after", "2"));
    let answer = place.ask(&account, "projects").json();
    assert_eq!(answer["code"], "limited");
    let until = answer["until"].as_i64().unwrap();
    app.next_of("code").await;
    assert_eq!(place.accounts()[0]["limitedUntil"], until);
    let before = host.asked();
    assert_eq!(place.wrong(&account, "items?list=created"), "limited");
    assert_eq!(host.asked(), before);
    // Then it works again.
    host.put(path, reply(200, &json!([])));
    let ends = Instant::now() + PATIENCE;
    while place.ask(&account, "projects").status != 200 {
        assert!(Instant::now() < ends);
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(place.accounts()[0]["limitedUntil"], json!(null));
    place.restart();
    place.good(&account, "projects");
}

#[tokio::test]
async fn at_most_four_questions_should_be_open() {
    let good = token("good");
    let host = github(&good);
    let place = Place::new(&host);
    let account = place.add(&of_github(&good));
    let slow = Reply {
        wait: Duration::from_millis(200),
        ..reply(200, &json!([]))
    };
    host.put("/user/repos?sort=pushed&per_page=50&page=1", slow);
    std::thread::scope(|scope| {
        for _ in 0..10 {
            scope.spawn(|| place.good(&account, "projects"));
        }
    });
    assert_eq!(host.inner.most.load(Ordering::SeqCst), 4);
}

// ---- Certificates ----

/// A certificate, and a server with it.
fn with_certificate(made: &rcgen::Certificate, key: &rcgen::KeyPair) -> Pretend {
    let key = PrivateKeyDer::try_from(key.serialize_der()).unwrap();
    let chain = vec![CertificateDer::from(made.der().to_vec())];
    #[expect(deprecated, reason = "the server uses it too")]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let config = rustls::ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(chain, key)
        .unwrap();
    Pretend::start_with(Some(Arc::new(config)))
}

#[tokio::test]
async fn a_certificate_of_ones_own_should_be_used_when_the_user_gave_it() {
    let good = token("lab");
    let hub = github("x");
    let place = Place::new(&hub);
    // As people make them: for signing, and with a name that is not the address.
    let key = rcgen::KeyPair::generate().unwrap();
    let mut wanted = rcgen::CertificateParams::new(vec!["git.acme.dev".to_owned()]).unwrap();
    wanted.is_ca = rcgen::IsCa::Ca(rcgen::BasicConstraints::Unconstrained);
    let own = wanted.self_signed(&key).unwrap();
    let host = with_certificate(&own, &key);
    fill_gitlab(&host, &good);
    let address = format!("https://localhost:{}", host.port);
    let mut body = of_gitlab(&host, &good);
    body["address"] = address.clone().into();
    let check = |body: &Value| place.server.try_post("/code/check", body).json();
    assert_eq!(check(&body)["code"], "certificate");
    body["certificate"] = "nothing".into();
    assert_eq!(place.server.try_post("/code/check", &body).status, 400);
    body["certificate"] = own.pem().into();
    assert_eq!(check(&body)["account"]["login"], "octo-dev");
    let account = place.add(&body);
    assert_eq!(account["certificate"], true);
    assert!(!account.to_string().contains("BEGIN"));
    let path = "/api/v4/projects?membership=true&order_by=last_activity_at&per_page=50&page=1";
    host.put(path, reply(200, &json!([])));
    place.good(&account, "projects");

    // One that is signed by it is good too, when its name is right.
    let issuer = rcgen::Issuer::from_params(&wanted, &key);
    for (name, works) in [("localhost", true), ("git.acme.dev", false)] {
        let leaf_key = rcgen::KeyPair::generate().unwrap();
        let leaf = rcgen::CertificateParams::new(vec![name.to_owned()]).unwrap();
        let leaf = leaf.signed_by(&leaf_key, &issuer).unwrap();
        let host = with_certificate(&leaf, &leaf_key);
        fill_gitlab(&host, &good);
        body["address"] = format!("https://localhost:{}", host.port).into();
        let answer = check(&body);
        assert_eq!(answer["account"].is_object(), works, "{name}: {answer}");
        if !works {
            assert_eq!(answer["code"], "certificate");
            assert_eq!(host.asked(), 0, "the token did not leave");
        }
    }
    // Another one with the same names is not.
    let other_key = rcgen::KeyPair::generate().unwrap();
    let other = wanted.self_signed(&other_key).unwrap();
    let host = with_certificate(&other, &other_key);
    fill_gitlab(&host, &good);
    body["address"] = format!("https://localhost:{}", host.port).into();
    assert_eq!(check(&body)["code"], "certificate");
    assert_eq!(host.asked(), 0);
}

// ---- Programs ----

#[tokio::test]
async fn the_sign_in_of_gh_should_be_used() {
    let (old, new) = (token("old"), token("new"));
    let host = github(&old);
    let place = Place::new(&host);
    let asked = json!({ "kind": "github", "address": "https://github.com" });
    let state = || place.server.post("/code/program", &asked).json();
    assert_eq!(state(), json!({ "state": "missing", "login": null }));
    place.program("gh", "exit 1");
    assert_eq!(state(), json!({ "state": "signed_out", "login": null }));
    let home = place.folder.path().to_str().unwrap();
    let script = |token: &str| {
        format!(
            "echo \"$@\" >> {home}/asked\nwhile read -r line; do echo input; done\n\
             case \"$ADE_EXTRA$ADE_TOKEN\" in ?*) exit 1;; esac\n\
             [ \"$1 $2 $3 $4\" = 'auth token --hostname github.com' ] && echo {token}\n"
        )
    };
    place.program("gh", &script(&old));
    assert_eq!(state(), json!({ "state": "ready", "login": "octo-dev" }));
    let mut wanted = asked.clone();
    wanted["how"] = "program".into();
    let account = place.add(&wanted);
    assert_eq!(
        (&account["how"], &account["rights"]),
        (&json!("program"), &json!(["repo", "read:org"]))
    );

    host.put(
        "/user/repos?sort=pushed&per_page=50&page=1",
        reply(200, &json!([])),
    );
    let runs = || {
        std::fs::read_to_string(format!("{home}/asked"))
            .unwrap()
            .lines()
            .count()
    };
    place.good(&account, "projects");
    let before = runs();
    place.good(&account, "projects");
    assert_eq!(runs(), before, "its token is kept for a while");

    // `gh` has another one now.
    host.throws_out();
    host.lets_in(&new);
    place.program("gh", &script(&new));
    place.good(&account, "projects");
    assert_eq!(runs(), before + 1);

    // The user signs out, and in again.
    host.throws_out();
    place.program("gh", "exit 1");
    assert_eq!(place.wrong(&account, "projects"), "ended");
    assert_eq!(place.accounts()[0]["state"], "ended");
    host.lets_in(&old);
    place.program("gh", &script(&old));
    place.good(&account, "projects");
    assert_eq!(place.accounts()[0]["state"], "ok");
    std::fs::remove_file(format!("{home}/bin/gh")).unwrap();
    host.throws_out();
    assert_eq!(place.wrong(&account, "projects"), "program");
    std::fs::remove_dir_all(format!("{home}/bin")).unwrap();
    for token in [old, new] {
        assert!(!folder_contains(place.folder.path(), &token));
    }
}

#[tokio::test]
async fn glab_should_answer_in_the_place_of_a_request() {
    let hub = github("x");
    let place = Place::new(&hub);
    let asked = json!({ "kind": "gitlab", "address": "https://git.acme.dev" });
    let state = || place.server.post("/code/program", &asked).json()["state"].clone();
    assert_eq!(state(), "missing");
    place.program("glab", "echo 'glab: not signed in' >&2; exit 1");
    assert_eq!(state(), "signed_out");
    let home = place.folder.path().to_str().unwrap();
    let script = format!(
        "echo \"$@\" >> {home}/asked\n\
         [ \"$1 $2 $3 $4 $5 $6 $7\" = 'api --hostname git.acme.dev --include --method GET --' ] || exit 2\n\
         case \"$8\" in\n\
         user) printf 'HTTP/2.0 200 OK\\nX-A: b\\r\\n\\r\\n{{\"username\":\"octo-dev\"}}';;\n\
         projects\\?*) printf 'HTTP/2.0 200 OK\\nLink: <x>; rel=\"next\"\\r\\n\\r\\n[]';;\n\
         merge_requests\\?*) [ -e {home}/slow ] && read line < {home}/slow; echo end >> {home}/ended;;\n\
         *) printf 'HTTP/2.0 401 Unauthorized\\nX-A: b\\r\\n\\r\\n{{}}'; exit 1;;\n\
         esac\n"
    );
    place.program("glab", &script);
    assert_eq!(state(), "ready");
    let mut wanted = asked.clone();
    wanted["how"] = "program".into();
    let account = place.add(&wanted);
    assert_eq!(
        (&account["login"], &account["rights"]),
        (&json!("octo-dev"), &json!(null))
    );
    let found = place.good(&account, "projects");
    assert_eq!(found, json!({ "projects": [], "next": "2" }));

    // It is never stopped in the middle, because it could lose its login.
    let pipe = format!("{home}/slow");
    let made = std::process::Command::new("mkfifo")
        .arg(&pipe)
        .status()
        .unwrap();
    assert!(made.success());
    assert_eq!(place.wrong(&account, "items?list=created"), "unreachable");
    let file = format!("{home}/ended");
    assert!(!Path::new(&file).exists());
    std::fs::write(&pipe, "go\n").unwrap();
    let ends = Instant::now() + PATIENCE;
    while !Path::new(&file).exists() {
        assert!(Instant::now() < ends, "it was stopped");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }

    assert_eq!(
        place.wrong(&account, "item?project=a/b&kind=issue&number=1"),
        "ended"
    );
    wanted["address"] = "https://acme.dev/gitlab".into();
    assert_eq!(place.server.try_post("/code/check", &wanted).status, 400);
}

// ---- Who gets what ----

#[tokio::test]
async fn two_accounts_should_never_mix() {
    let (one, two, three) = (token("one"), token("two"), token("three"));
    let (hub, lab, other) = (github(&one), gitlab(&two), gitlab(&three));
    let place = Place::new(&hub);
    let accounts = [
        place.add(&of_github(&one)),
        place.add(&of_gitlab(&lab, &two)),
        place.add(&of_gitlab(&other, &three)),
    ];
    for account in &accounts {
        place.ask(account, "projects");
        place.ask(account, "items?list=review");
    }
    for (host, token) in [(&hub, &one), (&lab, &two), (&other, &three)] {
        let heard = host.heard();
        assert!(heard.len() >= 3);
        assert!(heard.iter().all(|with| *with == format!("Bearer {token}")));
    }

    // Someone moved the sealed token of one to the address of another.
    let file = place.folder.path().join("ade.sqlite3");
    let saved = rusqlite::Connection::open(file).unwrap();
    let id = accounts[1]["id"].as_str().unwrap();
    let change = "UPDATE code_accounts SET address = ?1 WHERE id = ?2";
    saved
        .execute(change, [other.origin(), id.to_owned()])
        .unwrap();
    let before = other.asked();
    assert_eq!(place.wrong(&accounts[1], "projects"), "ended");
    assert_eq!(other.asked(), before);
}

#[tokio::test]
async fn nobody_but_the_app_here_should_get_to_the_accounts() {
    let good = token("good");
    let hub = github(&good);
    let two = Two::new(true, &["--code-test", &hub.origin()]);
    let server = &two.near.server;
    let account = server.post("/code/accounts", &of_github(&good)).json()["account"].clone();
    let id = account["id"].as_str().unwrap();
    let paths = [
        "/code/accounts".to_owned(),
        format!("/code/accounts/{id}/projects"),
    ];
    let pass = server
        .post(&format!("/servers/{}/pass", two.id), &json!({}))
        .json();
    let pass = format!("Bearer {}", pass["pass"].as_str().unwrap());
    let machine = two.far.server.ready["machinePort"].as_u64().unwrap() as u16;
    let app = format!("Bearer {}", server.token);
    for path in &paths {
        let status = two.phone.get(path).status;
        assert!(matches!(status, 401 | 404), "a phone: {status}");
        assert_eq!(
            two.phone.get(&two.at(path)).status,
            404,
            "a phone, further on"
        );
        let far = raw(machine, "GET", path, &[("Authorization", &pass)], "");
        assert_eq!(far.status, 404, "another computer");
        for (headers, who) in [
            (&[("Host", "localhost")][..], "no token"),
            (
                &[("Host", "localhost"), ("Authorization", "Bearer x")],
                "another token",
            ),
            (
                &[
                    ("Host", "localhost"),
                    ("Authorization", &app),
                    ("Origin", "https://a.example"),
                ],
                "another page",
            ),
            (
                &[("Host", "a.example"), ("Authorization", &app)],
                "another name",
            ),
        ] {
            let status = server.raw("GET", path, headers, "").status;
            assert!(matches!(status, 401 | 403), "{who}: {status}");
        }
    }

    // Phones and the apps of other computers hear nothing of it, not even that there was a change.
    let me = two.me();
    allow(server, &two.id, true);
    let pass = two
        .far
        .server
        .post(&format!("/servers/{me}/pass"), &json!({}))
        .json();
    let near = server.ready["machinePort"].as_u64().unwrap() as u16;
    let mut far = Socket::open(near, None).await.unwrap();
    far.send(json!({ "type": "hello", "token": pass["pass"] }))
        .await;
    assert_eq!(far.next().await.unwrap()["type"], "ready");
    let mut phone = two.phone.socket().await;
    let mut here = server.connect().await;
    server.post(&format!("/code/accounts/{id}/remove"), &json!({}));
    here.next_of("code").await;
    for other in [&mut phone, &mut far] {
        other.send(json!({ "type": "ping", "id": 1 })).await;
        loop {
            let message = other.next().await.unwrap();
            assert_ne!(message["type"], "code");
            if message["type"] == "pong" {
                break;
            }
        }
    }
}

#[tokio::test]
async fn an_agent_should_not_find_the_token() {
    let good = token("good");
    let host = github(&good);
    let home = Home::with(&["--noisy"], &["--code-test", &host.origin()]);
    home.server.post("/code/accounts", &of_github(&good));
    let mut chat = home.start("env").await;
    chat.done().await;
    let all = json!(chat.events).to_string();
    assert!(all.contains("PATH"));
    assert!(!all.contains(&good) && !all.contains("CODE"), "{all}");
    assert!(!home.logs().contains(&good));
    assert!(!folder_contains(home.folder.path(), &good));
}

#[tokio::test]
async fn a_computer_that_only_controls_others_should_have_accounts_too() {
    let good = token("good");
    let host = github(&good);
    let place = Place::with(&["--client", "--code-test", &host.origin()]);
    place.add(&of_github(&good));
    assert_eq!(place.accounts().len(), 1);
}
