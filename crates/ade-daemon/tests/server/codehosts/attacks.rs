//! Attacks from the security review of the accounts. Each test says what `docs/github-gitlab.md`
//! promises. Most of them worked in the review.

use rustls::server::{ClientHello, ResolvesServerCert};
use rustls::sign::CertifiedKey;

use super::*;

const PROJECTS: &str = "/user/repos?sort=pushed&per_page=50&page=1";
const LAB_PROJECTS: &str =
    "/api/v4/projects?membership=true&order_by=last_activity_at&per_page=50&page=1";

fn gh() -> Value {
    json!({ "kind": "github", "address": "https://github.com", "how": "program" })
}

fn glab() -> Value {
    json!({ "kind": "gitlab", "address": "https://git.acme.dev", "how": "program" })
}

fn lines(place: &Place, file: &str) -> Vec<String> {
    let text = std::fs::read_to_string(place.folder.path().join(file)).unwrap_or_default();
    text.lines().map(str::to_owned).collect()
}

/// A code host whose certificate can change, as when someone stands in the middle of the way.
#[derive(Debug)]
struct Changing(Mutex<Arc<CertifiedKey>>);

impl ResolvesServerCert for Changing {
    fn resolve(&self, _: ClientHello<'_>) -> Option<Arc<CertifiedKey>> {
        Some(Arc::clone(&self.0.lock().unwrap()))
    }
}

fn certified(certificate: &rcgen::Certificate, key: &rcgen::KeyPair) -> Arc<CertifiedKey> {
    let key = PrivateKeyDer::try_from(key.serialize_der()).unwrap();
    let key = rustls::crypto::ring::sign::any_supported_type(&key).unwrap();
    // This does not check that the two belong together.
    let chain = vec![CertificateDer::from(certificate.der().to_vec())];
    Arc::new(CertifiedKey::new(chain, key))
}

fn changing(first: Arc<CertifiedKey>) -> (Pretend, Arc<Changing>) {
    let changing = Arc::new(Changing(Mutex::new(first)));
    #[expect(deprecated, reason = "the server uses it too")]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let config = rustls::ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_cert_resolver(Arc::<Changing>::clone(&changing));
    (Pretend::start_with(Some(Arc::new(config))), changing)
}

fn self_signed() -> (rcgen::Certificate, rcgen::KeyPair) {
    let key = rcgen::KeyPair::generate().unwrap();
    let wanted = rcgen::CertificateParams::new(vec!["localhost".to_owned()]).unwrap();
    (wanted.self_signed(&key).unwrap(), key)
}

// ---- Where the token goes ----

/// "It is sealed together with the kind of host and the address. So an entry that someone moved is
/// noticed." The certificate decides as well who gets the token.
#[tokio::test]
async fn a_changed_certificate_in_the_database_should_be_noticed() {
    let good = token("lab");
    let hub = github("x");
    let place = Place::new(&hub);
    let (own, own_key) = self_signed();
    let (evil, evil_key) = self_signed();
    let (host, way) = changing(certified(&own, &own_key));
    fill_gitlab(&host, &good);
    host.put(LAB_PROJECTS, reply(200, &json!([])));
    let mut body = of_gitlab(&host, &good);
    body["address"] = format!("https://localhost:{}", host.port).into();
    body["certificate"] = own.pem().into();
    let account = place.add(&body);
    place.good(&account, "projects");

    // Someone in the middle. The certificate of the user stops them.
    *way.0.lock().unwrap() = certified(&evil, &evil_key);
    let before = host.asked();
    assert_eq!(place.wrong(&account, "projects"), "certificate");
    assert_eq!(host.asked(), before);

    // Now with one change in the database, and without the key of this computer.
    let saved = rusqlite::Connection::open(place.folder.path().join("ade.sqlite3")).unwrap();
    let change = "UPDATE code_accounts SET certificate = ?1";
    saved.execute(change, [evil.pem()]).unwrap();
    let answer = place.ask(&account, "projects");
    let leaked = host.heard().len() > before;
    assert!(
        !leaked,
        "the token went to the one in the middle: {}",
        answer.status
    );
}

/// Someone who has only the certificate, which is public, and not its key.
#[tokio::test]
async fn the_own_certificate_should_need_its_key() {
    let good = token("lab");
    let hub = github("x");
    let place = Place::new(&hub);
    let (own, own_key) = self_signed();
    let (_, evil_key) = self_signed();
    let (host, way) = changing(certified(&own, &own_key));
    fill_gitlab(&host, &good);
    let mut body = of_gitlab(&host, &good);
    body["address"] = format!("https://localhost:{}", host.port).into();
    body["certificate"] = own.pem().into();
    place.add(&body);
    let before = host.asked();
    *way.0.lock().unwrap() = certified(&own, &evil_key);
    let answer = place.server.try_post("/code/check", &body);
    assert!(answer.status >= 400, "{}", answer.body);
    assert_eq!(host.asked(), before);
}

/// The contract says only that the name does not matter.
#[tokio::test]
async fn an_own_certificate_that_ended_should_not_count() {
    let good = token("lab");
    let hub = github("x");
    let place = Place::new(&hub);
    let key = rcgen::KeyPair::generate().unwrap();
    let mut wanted = rcgen::CertificateParams::new(vec!["localhost".to_owned()]).unwrap();
    wanted.not_before = rcgen::date_time_ymd(2001, 1, 1);
    wanted.not_after = rcgen::date_time_ymd(2002, 1, 1);
    let own = wanted.self_signed(&key).unwrap();
    let host = with_certificate(&own, &key);
    fill_gitlab(&host, &good);
    let mut body = of_gitlab(&host, &good);
    body["address"] = format!("https://localhost:{}", host.port).into();
    body["certificate"] = own.pem().into();
    let answer = place.server.try_post("/code/check", &body);
    assert!(answer.status >= 400, "ended in 2002: {}", answer.body);
}

// ---- What is saved and shown ----

/// Files with the certificate and its key in one are usual. Only the certificate is needed.
#[tokio::test]
async fn a_key_next_to_the_certificate_should_not_be_saved() {
    let good = token("lab");
    let hub = github("x");
    let place = Place::new(&hub);
    let (own, key) = self_signed();
    let host = with_certificate(&own, &key);
    fill_gitlab(&host, &good);
    let mut body = of_gitlab(&host, &good);
    body["address"] = format!("https://localhost:{}", host.port).into();
    let pem = key.serialize_pem();
    body["certificate"] = format!("{pem}{}", own.pem()).into();
    place.add(&body);
    let secret = pem.lines().nth(1).unwrap();
    assert!(
        !folder_contains(place.folder.path(), secret),
        "the key of the server is in the database in the clear"
    );
}

/// "It is in no log, error, event or answer", and never in the database in the clear.
#[tokio::test]
async fn a_token_that_comes_back_as_a_name_should_not_be_saved_or_shown() {
    let good = token("lab");
    let hub = github("x");
    let place = Place::new(&hub);
    let host = gitlab(&good);
    let user = json!({ "username": good, "name": format!("Bearer {good}") });
    host.put("/api/v4/user", reply(200, &user));
    let wanted = of_gitlab(&host, &good);
    let checked = place.server.try_post("/code/check", &wanted);
    let added = place.server.try_post("/code/accounts", &wanted);
    let listed = place.server.get("/code/accounts");
    let shown = [&checked, &added, &listed]
        .iter()
        .filter(|answer| answer.body.contains(&good))
        .count();
    let saved = folder_contains(place.folder.path(), &good);
    assert!(
        shown == 0 && !saved,
        "in {shown} of 3 answers, in the database in the clear: {saved}"
    );
}

/// "GitHub, fine-grained token: GitHub doesn't say. The app says so, and never guesses." The header
/// can be there and empty. Then nobody knows what it may do either.
#[tokio::test]
async fn an_empty_list_of_rights_should_not_mean_that_there_are_none() {
    let good = token("app");
    let host = github(&good);
    let place = Place::new(&host);
    let user = json!({ "login": "octo-dev", "name": "Octo Dev" });
    host.put("/user", reply(200, &user).with("x-oauth-scopes", ""));
    let about = place.server.post("/code/check", &of_github(&good)).json();
    assert_eq!(about["account"]["rights"], json!(null), "{about}");
}

/// The list says what a sign-in may do. `gh auth refresh --scopes` gives it more at any time, and
/// the scopes of a classic token can be changed on the page of GitHub. Every answer has the header.
#[tokio::test]
async fn new_rights_should_be_noticed() {
    let good = token("gh");
    let host = github(&good);
    let place = Place::new(&host);
    let user = json!({ "login": "octo-dev", "name": "Octo Dev" });
    host.put(
        "/user",
        reply(200, &user).with("x-oauth-scopes", "read:org"),
    );
    place.program("gh", &format!("echo {good}"));
    let account = place.add(&gh());
    assert_eq!(account["rights"], json!(["read:org"]));
    let more = "read:org, repo, delete_repo";
    host.put("/user", reply(200, &user).with("x-oauth-scopes", more));
    host.put(
        PROJECTS,
        reply(200, &json!([])).with("x-oauth-scopes", more),
    );
    place.good(&account, "projects");
    let rights = place.accounts()[0]["rights"].clone();
    assert!(rights.to_string().contains("delete_repo"), "{rights}");
}

// ---- A hostile code host ----

fn memory(place: &Place, what: &str) -> usize {
    let id = place.server.child.id();
    let all = std::fs::read_to_string(format!("/proc/{id}/status")).unwrap();
    let line = all.lines().find(|line| line.starts_with(what)).unwrap();
    line.split_whitespace()
        .nth(1)
        .unwrap()
        .parse::<usize>()
        .unwrap()
        / 1024
}

/// "An answer has at most 8 MiB." What is made of it is far larger.
#[tokio::test]
async fn a_small_answer_should_not_need_much_memory() {
    let good = token("lab");
    let hub = github("x");
    let place = Place::new(&hub);
    let host = gitlab(&good);
    let account = place.add(&of_gitlab(&host, &good));
    let before = memory(&place, "VmHWM");
    // One that is refused, and the worst one that is read.
    for (count, filling) in [((8 * 1024 * 1024 - 2) / 7, 1), (19_000, 200)] {
        let objects = vec!["{\"\":0}"; count].join(",");
        let numbers = vec!["0"; filling * 1000].join(",");
        let body = format!("[{objects},{numbers}]");
        let large = Reply {
            body,
            ..reply(200, &json!(null))
        };
        host.put(LAB_PROJECTS, large);
        std::thread::scope(|scope| {
            for _ in 0..4 {
                scope.spawn(|| place.ask(&account, "projects"));
            }
        });
    }
    let after = memory(&place, "VmHWM");
    eprintln!("MEASURED: {before} MiB before, {after} MiB at most");
    assert!(after - before < 400, "{before} MiB, then {after} MiB");
}

/// "A page has up to 50."
#[tokio::test]
async fn a_page_should_have_at_most_fifty() {
    let good = token("lab");
    let hub = github("x");
    let place = Place::new(&hub);
    let host = gitlab(&good);
    let account = place.add(&of_gitlab(&host, &good));
    let one = json!({ "path_with_namespace": "a/b", "name": "b", "visibility": "public" });
    host.put(LAB_PROJECTS, reply(200, &json!(vec![one; 5_000])));
    let found = place.good(&account, "projects");
    let count = found["projects"].as_array().unwrap().len();
    assert!(count <= 50, "{count} projects on one page");
}

/// They are saved, sent with each list of the accounts, and drawn one by one.
#[tokio::test]
async fn the_rights_of_an_account_should_have_a_limit() {
    let good = token("lab");
    let hub = github("x");
    let place = Place::new(&hub);
    let host = gitlab(&good);
    let scopes: Vec<_> = (0..300_000).map(|i| format!("api_{i}")).collect();
    host.put(
        "/api/v4/personal_access_tokens/self",
        reply(200, &json!({ "scopes": scopes })),
    );
    let answer = place
        .server
        .try_post("/code/accounts", &of_gitlab(&host, &good));
    let listed = place.server.get("/code/accounts").body.len();
    assert!(
        listed < 100_000,
        "{}: the list of one account has {listed} bytes",
        answer.status
    );
}

/// "`until` says when to try again. Until then, the server asks nothing."
#[tokio::test]
async fn questions_that_wait_should_not_go_out_after_a_limit() {
    let good = token("good");
    let host = github(&good);
    let place = Place::new(&host);
    let account = place.add(&of_github(&good));
    let limit = Reply {
        wait: Duration::from_millis(300),
        ..reply(429, &json!({})).with("retry-after", "600")
    };
    host.put(PROJECTS, limit);
    let before = host.asked();
    std::thread::scope(|scope| {
        for _ in 0..16 {
            scope.spawn(|| place.ask(&account, "projects"));
        }
    });
    let asked = host.asked() - before;
    assert!(asked <= 4, "{asked} questions, and 4 can be open at a time");
}

/// A host that takes the question and then says nothing, or a little at a time without an end.
#[tokio::test]
async fn a_slow_answer_should_end_and_close_its_connection() {
    let good = token("lab");
    let hub = github("x");
    let place = Place::new(&hub);
    for kind in ["silent", "head", "body"] {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let (closed, when) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let (mut stream, closed) = (stream.unwrap(), closed.clone());
                std::thread::spawn(move || {
                    let start = Instant::now();
                    stream
                        .set_read_timeout(Some(Duration::from_millis(50)))
                        .unwrap();
                    let _ = stream.write_all(match kind {
                        "silent" => b"",
                        "head" => b"HTTP/1.1 200 OK\r\n",
                        _ => b"HTTP/1.1 200 OK\r\ntransfer-encoding: chunked\r\n\r\n",
                    });
                    let mut part = [0; 1024];
                    loop {
                        match stream.read(&mut part) {
                            Ok(0) => break,
                            Err(error) if error.kind() == std::io::ErrorKind::ConnectionReset => {
                                break;
                            }
                            _ => {}
                        }
                        let more: &[u8] = match kind {
                            "silent" => b"",
                            "head" => b"x: y\r\n",
                            _ => b"1\r\n \r\n",
                        };
                        if stream.write_all(more).is_err() {
                            break;
                        }
                    }
                    let _ = closed.send(start.elapsed());
                });
            }
        });
        let body = json!({
            "kind": "gitlab", "address": format!("http://localhost:{port}"), "how": "token",
            "token": good,
        });
        let start = Instant::now();
        let answer = place.server.try_post("/code/check", &body);
        assert!(answer.status >= 400);
        assert!(start.elapsed() < Duration::from_secs(5), "{kind}");
        for _ in 0..2 {
            let took = when.recv_timeout(Duration::from_secs(5)).expect(kind);
            assert!(took < Duration::from_secs(5), "{kind}: {took:?}");
        }
    }
}

// ---- gh and glab ----

/// "Two accounts never mix." `gh auth switch` makes `gh` another person.
#[tokio::test]
async fn an_account_through_gh_should_stay_the_same_person() {
    let (one, two) = (token("one"), token("two"));
    let host = github(&one);
    let mut place = Place::new(&host);
    place.program("gh", &format!("echo {one}"));
    let account = place.add(&gh());
    assert_eq!(account["login"], "octo-dev");
    // `gh` has two accounts, and the user switched to the other one.
    host.throws_out();
    host.lets_in(&two);
    let user = json!({ "login": "someone-else", "name": "Someone" });
    host.put("/user", reply(200, &user).with("x-oauth-scopes", "repo"));
    host.put(PROJECTS, reply(200, &json!([])));
    place.program("gh", &format!("echo {two}"));
    place.restart();
    let answer = place.ask(&account, "projects");
    let login = place.accounts()[0]["login"].clone();
    assert!(
        answer.status >= 400 || login == "someone-else",
        "{} for {login}, asked with the token of someone-else",
        answer.status
    );
}

/// The same with `glab`, which has one person for each address.
#[tokio::test]
async fn an_account_through_glab_should_stay_the_same_person() {
    let hub = github("x");
    let mut place = Place::new(&hub);
    let answer = |user: &str| {
        format!(
            "case \"$*\" in *' user') body='{{\"username\":\"{user}\"}}';; *) body='[]';; esac\n\
             printf 'HTTP/2.0 200 OK\\nX-A: b\\r\\n\\r\\n%s' \"$body\""
        )
    };
    place.program("glab", &answer("octo-dev"));
    let account = place.add(&glab());
    place.good(&account, "projects");
    place.program("glab", &answer("someone-else"));
    place.restart();
    assert_eq!(place.wrong(&account, "projects"), "ended");
    place.program("glab", &answer("octo-dev"));
    place.good(&account, "projects");
}

/// Two that renew one sign-in at the same moment can lose it.
#[tokio::test]
async fn gh_should_not_run_twice_at_the_same_time() {
    let good = token("gh");
    let host = github(&good);
    let place = Place::new(&host);
    let home = place.folder.path().to_str().unwrap();
    place.program("gh", &format!("echo {good}"));
    place.add(&gh());
    place.program(
        "gh",
        &format!("echo $$ >> {home}/started\nexec /bin/sleep 30"),
    );
    let asked = json!({ "kind": "github", "address": "https://github.com" });
    std::thread::scope(|scope| {
        for _ in 0..12 {
            scope.spawn(|| place.server.try_post("/code/program", &asked));
        }
    });
    let alive: Vec<_> = lines(&place, "started")
        .into_iter()
        .filter(|pid| crate::support::is_alive(pid))
        .collect();
    for pid in &alive {
        let _ = std::process::Command::new("kill").arg(pid).status();
    }
    assert!(alive.len() <= 1, "{} of them run", alive.len());
}

/// "glab renews its login itself, and a second program that did that would break it."
#[tokio::test]
async fn glab_should_not_run_twice_at_the_same_time() {
    let hub = github("x");
    let place = Place::new(&hub);
    let home = place.folder.path().to_str().unwrap();
    let answer = "printf 'HTTP/2.0 200 OK\\nX-A: b\\r\\n\\r\\n{\"username\":\"octo-dev\"}'";
    place.program("glab", answer);
    let account = place.add(&glab());
    place.program(
        "glab",
        &format!("echo + >> {home}/runs\n/bin/sleep 0.3\necho - >> {home}/runs\n{answer}"),
    );
    std::thread::scope(|scope| {
        for _ in 0..8 {
            scope.spawn(|| place.ask(&account, "projects"));
        }
    });
    let (mut now, mut most) = (0, 0);
    for line in lines(&place, "runs") {
        now += if line == "+" { 1 } else { -1 };
        most = most.max(now);
    }
    assert!(most <= 1, "{most} at the same time");
}

/// `glab` gave its answer and ended. Something that it started still has its output open.
#[tokio::test]
async fn a_glab_that_ended_should_give_its_place_back() {
    let hub = github("x");
    let place = Place::new(&hub);
    let home = place.folder.path().to_str().unwrap();
    let answer = "printf 'HTTP/2.0 200 OK\\nX-A: b\\r\\n\\r\\n{\"username\":\"octo-dev\"}'";
    place.program("glab", answer);
    let account = place.add(&glab());
    place.program(
        "glab",
        &format!("/bin/sleep 60 &\necho $! >> {home}/left\n{answer}"),
    );
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| place.ask(&account, "projects"));
        }
    });
    place.program("glab", "printf 'HTTP/2.0 200 OK\\nX-A: b\\r\\n\\r\\n[]'");
    let status = place.ask(&account, "projects").status;
    for pid in lines(&place, "left") {
        let _ = std::process::Command::new("kill").arg(pid).status();
    }
    assert_eq!(
        status, 200,
        "no question goes out for this account any more"
    );
}

/// The program goes on also when ADE itself ends.
#[tokio::test]
async fn gh_should_not_be_stopped_when_the_server_ends() {
    let host = github("x");
    let mut place = Place::new(&host);
    let home = place.folder.path().to_str().unwrap().to_owned();
    place.program(
        "gh",
        &format!("echo x >> {home}/started\n/bin/sleep 5\necho x >> {home}/ended"),
    );
    let asked = json!({ "kind": "github", "address": "https://github.com" });
    place.server.try_post("/code/program", &asked);
    assert_eq!(lines(&place, "started").len(), 1);
    place.server.signal("-TERM");
    place.server.child.wait().unwrap();
    assert!(lines(&place, "ended").is_empty());
    tokio::time::sleep(Duration::from_secs(4)).await;
    assert_eq!(lines(&place, "ended").len(), 1);
}
