//! The marketplace against a pretend registry, and a pretend npm. `docs/marketplace.md` is the
//! contract. No test here asks a real registry.

use std::collections::HashMap;
use std::ffi::OsString;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};

use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::agents::{Chat, agents_of, fake_agent, text};
use crate::support::{PATIENCE, Server, TOKEN};

// ---- A pretend registry ----

#[derive(Clone)]
struct Reply {
    status: u16,
    headers: Vec<(&'static str, String)>,
    body: Vec<u8>,
    /// It sends the first half, and the rest when the gate opens.
    is_slow: bool,
}

#[derive(Default)]
struct Inner {
    replies: Mutex<HashMap<String, Reply>>,
    asked: Mutex<Vec<String>>,
    open: Mutex<bool>,
    gate: Condvar,
}

#[derive(Clone)]
struct Registry {
    port: u16,
    inner: Arc<Inner>,
}

impl Registry {
    fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let inner = Arc::new(Inner::default());
        let registry = Self { port, inner };
        let inner = Arc::clone(&registry.inner);
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let (inner, stream) = (Arc::clone(&inner), stream.unwrap());
                std::thread::spawn(move || inner.serve(stream));
            }
        });
        registry
    }

    fn at(&self, path: &str) -> String {
        format!("http://localhost:{}{path}", self.port)
    }

    fn put(&self, path: &str, body: impl Into<Vec<u8>>) {
        self.reply(path, 200, &[], body);
    }

    fn reply(
        &self,
        path: &str,
        status: u16,
        headers: &[(&'static str, &str)],
        body: impl Into<Vec<u8>>,
    ) {
        let headers = { headers.iter() }.map(|(name, value)| (*name, (*value).to_owned()));
        let reply = Reply {
            status,
            headers: headers.collect(),
            body: body.into(),
            is_slow: false,
        };
        let mut replies = self.inner.replies.lock().unwrap();
        replies.insert(path.to_owned(), reply);
    }

    fn make_slow(&self, path: &str) {
        let mut replies = self.inner.replies.lock().unwrap();
        replies.get_mut(path).unwrap().is_slow = true;
    }

    fn open_gate(&self) {
        *self.inner.open.lock().unwrap() = true;
        self.inner.gate.notify_all();
    }

    fn asked(&self, path: &str) -> usize {
        let asked = self.inner.asked.lock().unwrap();
        asked.iter().filter(|one| one.starts_with(path)).count()
    }

    /// A list with these agents, and enough others.
    fn list(&self, agents: &[Value]) {
        let others = (0..30).map(|number| {
            json!({
                "id": format!("other-{number}"), "name": format!("Other {number}"),
                "version": "1.0.0", "description": "Something else",
                "distribution": { "npx": { "package": format!("other-{number}@1.0.0") } },
            })
        });
        let all: Vec<_> = agents.iter().cloned().chain(others).collect();
        self.put("/registry.json", json!({ "agents": all }).to_string());
    }

    /// Packs the pretend agent, and gives its entry.
    fn agent(&self, version: &str) -> Value {
        let path = format!("/acme-{version}.tar.gz");
        let archive = pack(version);
        let sha256 = hex(&Sha256::digest(&archive));
        self.put(&path, archive);
        json!({
            "id": "acme", "name": "Acme", "version": version, "description": "Writes code",
            "authors": ["Acme Inc."], "license": "MIT", "website": "https://acme.example",
            "icon": self.at("/acme.svg"),
            "distribution": { "binary": { platform(): {
                "archive": self.at(&path), "cmd": "./bin/acme", "sha256": sha256,
                "env": { "ACME_ACP": "1" },
            } } },
        })
    }
}

impl Inner {
    fn serve(&self, stream: std::net::TcpStream) {
        let mut stream = BufReader::new(stream);
        let mut head = String::new();
        while !head.ends_with("\r\n\r\n") {
            if !matches!(stream.read_line(&mut head), Ok(1..)) {
                return;
            }
        }
        let path = head.split(' ').nth(1).unwrap().to_owned();
        let lower = head.to_ascii_lowercase();
        assert!(!lower.contains("authorization") && !lower.contains("cookie"));
        let found = self.replies.lock().unwrap().get(&path).cloned();
        self.asked.lock().unwrap().push(path);
        let reply = found.unwrap_or(Reply {
            status: 404,
            headers: Vec::new(),
            body: b"{}".to_vec(),
            is_slow: false,
        });
        let mut answer = format!(
            "HTTP/1.1 {} X\r\nConnection: close\r\nContent-Length: {}\r\n",
            reply.status,
            reply.body.len()
        );
        for (name, value) in reply.headers {
            answer.push_str(&format!("{name}: {value}\r\n"));
        }
        answer.push_str("\r\n");
        let stream = stream.get_mut();
        let half = if reply.is_slow {
            reply.body.len() / 2
        } else {
            0
        };
        // Who stops a download reads no further.
        let _ = stream.write_all(&[answer.as_bytes(), &reply.body[..half]].concat());
        let _ = stream.flush();
        if reply.is_slow {
            let open = self.open.lock().unwrap();
            drop(self.gate.wait_while(open, |open| !*open).unwrap());
        }
        let _ = stream.write_all(&reply.body[half..]);
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn platform() -> String {
    let system = if cfg!(target_os = "macos") {
        "darwin"
    } else {
        "linux"
    };
    format!("{system}-{}", std::env::consts::ARCH)
}

/// A program that becomes the pretend agent, and says which version it is.
fn script(version: &str) -> String {
    let agent = fake_agent();
    let agent = agent.to_str().unwrap();
    format!("#!/bin/sh\nexport ACME_BUILD={version}\nexec '{agent}' \"$@\"\n")
}

fn pack(version: &str) -> Vec<u8> {
    let packer = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    let mut archive = tar::Builder::new(packer);
    for (name, body) in [
        ("bin/acme", script(version)),
        ("README.md", "Read".to_owned()),
    ] {
        let mut header = tar::Header::new_gnu();
        header.set_mode(0o755);
        header.set_size(body.len() as u64);
        header.set_cksum();
        archive
            .append_data(&mut header, name, body.as_bytes())
            .unwrap();
    }
    archive.into_inner().unwrap().finish().unwrap()
}

// ---- A server that uses it ----

struct Shop {
    folder: tempfile::TempDir,
    registry: Registry,
    server: Server,
}

impl Shop {
    fn new() -> Self {
        let folder = tempfile::tempdir().unwrap();
        for name in ["project", "data", "bin"] {
            std::fs::create_dir(folder.path().join(name)).unwrap();
        }
        let registry = Registry::start();
        let server = Self::serve(folder.path(), &registry, &[], None);
        Self {
            folder,
            registry,
            server,
        }
    }

    fn serve(folder: &Path, registry: &Registry, more: &[&str], token: Option<&str>) -> Server {
        let origin = registry.at("");
        let flags = [&["--market-test", origin.as_str()], more].concat();
        // No other node or uv of this computer.
        let path = OsString::from(folder.join("bin"));
        let logs = std::process::Stdio::inherit();
        let variables = [("PATH", path)];
        Server::start_as(&folder.join("data"), &flags, token, logs, &variables)
    }

    fn restart(&mut self, more: &[&str], token: Option<&str>) {
        let _ = self.server.child.kill();
        let _ = self.server.child.wait();
        self.server = Self::serve(self.folder.path(), &self.registry, more, token);
    }

    fn program(&self, name: &str, script: &str) {
        let path = self.folder.path().join("bin").join(name);
        std::fs::write(&path, script).unwrap();
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    fn look(&self, what: &str) {
        let body = json!({ "what": what, "force": true });
        self.server.post("/market/look", &body);
    }

    fn page(&self) -> Value {
        self.server.get("/market/agents").json()
    }

    fn agent(&self, id: &str) -> Value {
        let page = self.page();
        let all = page["agents"].as_array().unwrap();
        let found = all.iter().find(|agent| agent["id"] == id);
        found.unwrap_or(&Value::Null).clone()
    }

    fn apps(&self) -> Vec<Value> {
        let page = self.server.get("/market/apps").json();
        page["apps"].as_array().unwrap().clone()
    }

    fn install(&self, id: &str) -> crate::support::Answer {
        let print = self.agent(id)["print"].clone();
        let path = format!("/market/agents/{id}/install");
        self.server.try_post(&path, &json!({ "print": print }))
    }

    /// Installs, and waits for the end of it.
    async fn installed(&self, id: &str) -> Value {
        let mut socket = self.server.connect().await;
        let answer = self.install(id);
        assert_eq!(answer.status, 200, "{}", answer.body);
        loop {
            let agent = self.agent(id);
            if agent["job"].is_null() {
                return agent;
            }
            socket.next_of("market").await;
        }
    }

    /// What is in the folder of an agent.
    fn versions(&self, id: &str) -> Vec<PathBuf> {
        let folder = self.folder.path().join("data/agents").join(id);
        let Ok(all) = std::fs::read_dir(folder) else {
            return Vec::new();
        };
        all.map(|entry| entry.unwrap().path()).collect()
    }

    /// Old files go a moment later.
    async fn has_versions(&self, id: &str, count: usize) {
        let wait = async {
            while self.versions(id).len() != count {
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
        };
        let waited = tokio::time::timeout(PATIENCE, wait).await;
        assert!(waited.is_ok(), "{:?}", self.versions(id));
    }

    async fn chat(&self, agent: &str, text: &str) -> Chat<'_> {
        let folder = self.folder.path().join("project");
        let body = json!({ "agent": agent, "text": text, "folder": folder });
        let session = self.server.post("/sessions", &body).json()["session"].clone();
        let id = session["id"].as_str().unwrap().to_owned();
        let mut socket = self.server.connect().await;
        socket.subscribe(&id, 0).await;
        Chat {
            server: &self.server,
            socket,
            id,
            events: Vec::new(),
            seen: 0,
        }
    }

    fn known(&self) -> Vec<String> {
        let list = self.server.get("/agents").json();
        let all = list["agents"].as_array().unwrap();
        all.iter()
            .map(|agent| agent["id"].as_str().unwrap().to_owned())
            .collect()
    }
}

// ---- The lists ----

#[tokio::test]
async fn the_lists_should_be_there_without_a_connection() {
    let mut shop = Shop::new();
    let page = shop.page();
    assert!(page["agents"].as_array().unwrap().len() > 40);
    assert_eq!(
        (&page["readAt"], &page["problem"]),
        (&json!(null), &json!(null))
    );
    assert_eq!(page["canInstall"], true);
    let apps = shop.apps();
    assert!(apps.len() > 15 && apps.iter().all(|app| app["pick"]["logo"].is_string()));
    // Nothing was asked because somebody looked at the page.
    assert_eq!(shop.registry.asked("/"), 0);

    // The registry answers, and then it doesn't.
    shop.registry.list(&[shop.registry.agent("1.0.0")]);
    let icon = "<svg xmlns=\"http://www.w3.org/2000/svg\"/>";
    shop.registry.put("/acme.svg", icon);
    shop.look("agents");
    let page = shop.page();
    assert_eq!(page["agents"].as_array().unwrap().len(), 31);
    assert!(page["readAt"].is_i64() && page["problem"].is_null());
    let acme = shop.agent("acme");
    let page = shop.page();
    let icon = page["icons"][acme["icon"].as_str().unwrap()].as_str();
    assert!(icon.unwrap().starts_with("data:image/svg"));
    assert_eq!(acme["authors"], json!(["Acme Inc."]));

    // A look that nobody forces asks nothing when the list is new.
    let asked = shop.registry.asked("/registry.json");
    shop.server
        .post("/market/look", &json!({ "what": "agents" }));
    assert_eq!(shop.registry.asked("/registry.json"), asked);

    for (body, problem) in [
        (
            json!({ "agents": [shop.registry.agent("2.0.0")] }).to_string(),
            "fewer",
        ),
        (json!({ "agents": [] }).to_string(), "strange"),
        ("<html>".to_owned(), "strange"),
        ("[".repeat(100_000), "strange"),
    ] {
        shop.registry.put("/registry.json", body);
        shop.look("agents");
        let page = shop.page();
        assert_eq!(page["problem"], problem);
        assert_eq!(page["agents"].as_array().unwrap().len(), 31);
    }
    shop.registry.reply("/registry.json", 503, &[], "");
    shop.look("agents");
    assert_eq!(shop.page()["problem"], "busy");
    // Another place is never asked, also when the registry says so.
    let to = shop.registry.at("/other.json");
    shop.registry
        .reply("/registry.json", 302, &[("Location", &to)], "");
    shop.look("agents");
    assert_eq!(shop.registry.asked("/other.json"), 0);

    shop.restart(&[], None);
    let page = shop.page();
    assert_eq!(page["agents"].as_array().unwrap().len(), 31);
    assert!(page["readAt"].is_i64());
    assert!(shop.agent("acme")["icon"].is_string());
}

fn app(name: &str, title: &str) -> Value {
    json!({
        "server": {
            "name": name, "title": title, "version": "1.0.0", "description": "Does things",
            "remotes": [{ "type": "streamable-http", "url": "https://acme.example/mcp" }],
        },
        "_meta": { "io.modelcontextprotocol.registry/official": { "status": "active" } },
    })
}

#[tokio::test]
async fn a_search_should_save_what_it_finds() {
    let mut shop = Shop::new();
    let search = "/v0.1/servers?limit=100&version=latest&search=acme%20%26%20co";
    let mut hidden = app("io.github.acme/hidden", "Hid\u{202e}den");
    hidden["server"]["description"] = "Does\u{200b} things".into();
    let mut gone = app("io.github.acme/gone", "Gone");
    gone["_meta"]["io.modelcontextprotocol.registry/official"]["status"] = "deleted".into();
    let answer = json!({ "servers": [
        app("example.acme/mcp", "Acme"),
        app("io.github.somebody/notion", "N\u{43e}tion"),
        hidden,
        gone,
        app("io.github.acme/b\u{200b}ad", "Bad"),
        app("com.notion/mcp", "Notion"),
    ] });
    shop.registry.put(search, answer.to_string());
    let found = shop
        .server
        .post("/market/search", &json!({ "text": " acme & co " }))
        .json();
    let names = [
        "example.acme/mcp",
        "io.github.somebody/notion",
        "io.github.acme/hidden",
        "com.notion/mcp",
    ];
    assert_eq!(found["names"], json!(names));

    let check = |shop: &Shop| {
        let apps = shop.apps();
        let of = |name: &str| apps.iter().find(|app| app["id"] == name).unwrap();
        let acme = of("example.acme/mcp");
        assert_eq!(
            (&acme["publisher"], &acme["pick"]),
            (&json!("acme.example"), &json!(null))
        );
        assert_eq!(
            (&acme["looksLike"], &acme["elsewhere"]),
            (&json!(null), &json!(null))
        );
        assert_eq!(of("io.github.somebody/notion")["looksLike"], "notion.com");
        let hidden = of("io.github.acme/hidden");
        assert_eq!(hidden["hidden"], true);
        assert_eq!(hidden["name"], "Hid<U+202E>den");
        assert_eq!(hidden["elsewhere"], "acme.example");
        // The chosen one stays as it was.
        assert_eq!(of("com.notion/mcp")["pick"]["category"], "documents");
        let same = apps.iter().filter(|app| app["id"] == "com.notion/mcp");
        assert_eq!(same.count(), 1);
        assert!(!apps.iter().any(|app| app["id"] == "io.github.acme/gone"));
    };
    check(&shop);
    shop.restart(&[], None);
    check(&shop);

    // One that the registry took away since then goes when somebody looks at it.
    let path = "/v0.1/servers/example.acme%2Fmcp/versions/latest";
    let mut deleted = app("example.acme/mcp", "Acme");
    deleted["_meta"]["io.modelcontextprotocol.registry/official"]["status"] = "deleted".into();
    shop.registry.reply(path, 503, &[], "");
    let look = json!({ "app": "example.acme/mcp" });
    shop.server.post("/market/look", &look);
    check(&shop);
    shop.registry.put(path, deleted.to_string());
    shop.server.post("/market/look", &look);
    let apps = shop.apps();
    assert!(!apps.iter().any(|app| app["id"] == "example.acme/mcp"));

    for text in ["", "  ", &"a".repeat(101)] {
        let answer = shop
            .server
            .try_post("/market/search", &json!({ "text": text }));
        assert_eq!(answer.status, 400);
    }
    // Nobody answers this one with a list.
    let answer = shop
        .server
        .try_post("/market/search", &json!({ "text": "x" }));
    assert_eq!(answer.status, 502);
}

#[tokio::test]
async fn an_app_should_have_the_picture_of_its_publisher() {
    let mut shop = Shop::new();
    let names = [
        "io.github.acme/one",
        "io.github.acme/two",
        "example.storefront/x",
        "example.nothing/x",
        "example.busy/x",
        "io.github.somebody/notion",
    ];
    let servers: Vec<_> = names.iter().map(|name| app(name, "")).collect();
    let search = "/v0.1/servers?limit=100&version=latest&search=acme";
    let answer = json!({ "servers": servers });
    shop.registry.put(search, answer.to_string());
    shop.server
        .post("/market/search", &json!({ "text": "acme" }));
    let png = |side: u32| {
        let head = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR";
        [&head[..], &side.to_be_bytes(), &side.to_be_bytes()].concat()
    };
    let logo = |shop: &Shop, name: &str| {
        let answer = shop.server.get(&format!("/market/logo?app={name}"));
        (
            answer.status,
            answer.head.contains("content-type: image/png"),
        )
    };
    let (none, is_png) = ((204, false), (200, true));

    // An account, over the redirect that GitHub sends. Two apps of it are one question.
    let account = "/logos/github.com/acme.png?size=96";
    let to = shop.registry.at("/avatar");
    shop.registry.reply(account, 302, &[("Location", &to)], "");
    shop.registry.put("/avatar", png(96));
    assert_eq!(logo(&shop, names[0]), is_png);
    assert_eq!(logo(&shop, names[1]), is_png);
    assert_eq!(shop.registry.asked(account), 1);

    // The domain of a company, whose page says where its icon is. One that is too large is no icon.
    let site = "/logos/storefront.example/";
    shop.registry
        .put(&format!("{site}apple-touch-icon.png"), png(5_000));
    shop.registry
        .put(site, "<html><link rel=icon href=\"icon?a=1&amp;b=2\">");
    shop.registry.put(&format!("{site}icon?a=1&b=2"), png(48));
    assert_eq!(logo(&shop, names[2]), is_png);

    // Nothing is known, so nothing is asked again. A site that is busy is another thing.
    assert_eq!(logo(&shop, names[3]), none);
    let asked = shop.registry.asked("/logos/nothing.example");
    assert_eq!(asked, 3);
    assert_eq!(logo(&shop, names[3]), none);
    assert_eq!(shop.registry.asked("/logos/nothing.example"), asked);
    for path in ["apple-touch-icon.png", "favicon.ico", ""] {
        let path = format!("/logos/busy.example/{path}");
        shop.registry.reply(&path, 503, &[], "");
    }
    let unknown = (503, false);
    assert_eq!(logo(&shop, names[4]), unknown);
    let icon = "/logos/busy.example/favicon.ico";
    shop.registry.put(icon, png(32));
    // It is left alone for a while.
    assert_eq!(logo(&shop, names[4]), unknown);

    // No picture for one with the name of somebody else, for a chosen one, and for an unknown one.
    for name in [names[5], "com.notion/mcp", "io.github.acme/three"] {
        assert_eq!(logo(&shop, name), none);
    }
    assert_eq!(shop.registry.asked("/logos/github.com/somebody"), 0);
    assert_eq!(shop.registry.asked("/logos/notion"), 0);

    shop.restart(&[], None);
    assert_eq!(logo(&shop, names[0]), is_png);
    assert_eq!(logo(&shop, names[4]), is_png);
    assert_eq!(shop.registry.asked(account), 1);
}

#[tokio::test]
async fn a_chosen_app_that_was_taken_back_should_go() {
    let shop = Shop::new();
    for app in shop.apps() {
        let id = app["id"].as_str().unwrap();
        let path = format!("/v0.1/servers/{}/versions/latest", id.replace('/', "%2F"));
        let mut answer = self::app(id, "Another title");
        if id == "com.notion/mcp" {
            answer["_meta"]["io.modelcontextprotocol.registry/official"]["status"] =
                "deleted".into();
        }
        shop.registry.put(&path, answer.to_string());
    }
    let before = shop.apps().len();
    shop.look("apps");
    let apps = shop.apps();
    assert_eq!(apps.len(), before - 1);
    assert!(!apps.iter().any(|app| app["id"] == "com.notion/mcp"));
    // The words stay those of ADE.
    assert!(apps.iter().all(|app| app["name"] != "Another title"));
    assert!(apps.iter().all(|app| app["version"] == "1.0.0"));
}

// ---- Agents ----

#[tokio::test]
async fn an_agent_should_be_installed_used_updated_and_removed() {
    let mut shop = Shop::new();
    shop.registry.list(&[shop.registry.agent("1.0.0")]);
    shop.look("agents");
    let before = shop.agent("acme");
    assert_eq!(before["way"]["kind"], "program");
    assert_eq!(
        (&before["asks"], &before["installed"]),
        (&json!(false), &json!(null))
    );
    let acme = shop.installed("acme").await;
    assert_eq!(acme["failed"], json!(null));
    assert_eq!(acme["installed"]["version"], "1.0.0");
    let icon = |shop: &Shop| {
        let list = shop.server.get("/agents").json();
        list["agents"][0]["icon"].clone()
    };
    assert_eq!(icon(&shop), json!(null));
    shop.registry.put("/acme.svg", "<svg/>");
    shop.look("agents");
    assert!(icon(&shop).is_string());
    assert_eq!(acme["installed"]["sha256"], before["way"]["sha256"]);
    assert_eq!(acme["update"], false);
    assert_eq!(shop.known(), ["acme"]);
    let [version] = &shop.versions("acme")[..] else {
        panic!("{:?}", shop.versions("acme"));
    };
    assert!(!version.join("download").exists());

    // It works, also after a start without the registry.
    shop.registry.reply("/registry.json", 503, &[], "");
    shop.restart(&[], None);
    assert!(icon(&shop).is_string());
    let mut chat = shop.chat("acme", "printenv").await;
    let said = text(&chat.done().await);
    assert!(
        said.contains("ACME_BUILD=1.0.0") && said.contains("ACME_ACP=1"),
        "{said}"
    );
    assert!(!said.contains("ADE_"));

    // While the next version comes, a session goes on with the one before.
    shop.registry.list(&[shop.registry.agent("2.0.0")]);
    shop.look("agents");
    assert_eq!(shop.agent("acme")["update"], true);
    chat.send("slow").await;
    chat.until(|event| event["kind"] == "text_delta").await;
    let acme = shop.installed("acme").await;
    assert_eq!(acme["installed"]["version"], "2.0.0");
    assert_eq!(shop.versions("acme").len(), 2);
    assert_eq!(agents_of(&shop.server).len(), 1);

    // Nobody takes it away from a session that works.
    let answer = shop
        .server
        .try_post("/market/agents/acme/remove", &json!({}));
    assert_eq!(answer.status, 409, "{}", answer.body);
    assert_eq!(shop.known(), ["acme"]);

    chat.stop().await;
    chat.done().await;
    // The next start takes the new one, and then nobody has the old one.
    let mut other = shop.chat("acme", "printenv").await;
    let said = text(&other.done().await);
    assert!(said.contains("ACME_BUILD=2.0.0"), "{said}");
    let said = text(&chat.say("hello").await);
    assert!(!said.is_empty());

    // Both are idle now, so it can go.
    shop.server.post("/market/agents/acme/remove", &json!({}));
    assert!(shop.known().is_empty());
    assert_eq!(shop.agent("acme")["installed"], json!(null));
    shop.has_versions("acme", 0).await;
    let answer = shop
        .server
        .try_post("/market/agents/acme/remove", &json!({}));
    assert_eq!(answer.status, 404);
    // Its sessions can still be read.
    assert!(!chat.page()["rows"].as_array().unwrap().is_empty());
}

#[tokio::test]
async fn an_idle_session_should_let_an_old_version_go() {
    let shop = Shop::new();
    shop.registry.list(&[shop.registry.agent("1.0.0")]);
    shop.look("agents");
    shop.installed("acme").await;
    let mut chat = shop.chat("acme", "hello").await;
    chat.done().await;
    shop.registry.list(&[shop.registry.agent("2.0.0")]);
    shop.look("agents");
    shop.installed("acme").await;
    shop.has_versions("acme", 1).await;
    let said = text(&chat.say("printenv").await);
    assert!(said.contains("ACME_BUILD=2.0.0"), "{said}");
}

#[tokio::test]
async fn a_wrong_hash_should_install_nothing() {
    let shop = Shop::new();
    let mut entry = shop.registry.agent("1.0.0");
    let wrong = "ab".repeat(32);
    entry["distribution"]["binary"][platform()]["sha256"] = wrong.as_str().into();
    shop.registry.list(&[entry]);
    shop.look("agents");
    let acme = shop.installed("acme").await;
    let failed = &acme["failed"];
    assert_eq!(
        (&failed["code"], &failed["expected"]),
        (&json!("hash"), &json!(wrong))
    );
    assert_eq!(failed["got"], hex(&Sha256::digest(pack("1.0.0"))));
    assert_eq!(acme["installed"], json!(null));
    assert!(shop.known().is_empty() && shop.versions("acme").is_empty());

    // Without one, it is installed, and the page shows the one of the download.
    let mut entry = shop.registry.agent("1.0.0");
    entry["distribution"]["binary"][platform()]["sha256"] = json!(null);
    shop.registry.list(&[entry]);
    shop.look("agents");
    // What went wrong was about the entry before.
    assert_eq!(shop.agent("acme")["failed"], json!(null));
    let acme = shop.installed("acme").await;
    assert_eq!(acme["failed"], json!(null));
    assert_eq!(
        acme["installed"]["sha256"],
        hex(&Sha256::digest(pack("1.0.0")))
    );
}

#[tokio::test]
async fn a_download_that_goes_wrong_should_leave_nothing() {
    let shop = Shop::new();
    shop.registry.list(&[shop.registry.agent("1.0.0")]);
    shop.look("agents");
    let path = "/acme-1.0.0.tar.gz";
    let other = Registry::start();
    other.put("/evil", "evil");
    let long = format!("/signed?key={}", "a".repeat(3_000));
    for (to, code) in [
        // Another program on this computer.
        (other.at("/evil"), "download"),
        ("http://acme.example/x".to_owned(), "download"),
        ("https://localhost/x".to_owned(), "download"),
        ("https://192.168.0.1/x".to_owned(), "download"),
        ("file:///etc/hosts".to_owned(), "download"),
        (path.to_owned(), "download"),
        (shop.registry.at("/missing"), "download"),
        // This one is allowed, and another file.
        (long.clone(), "hash"),
    ] {
        shop.registry.put(&long, "something else");
        shop.registry.reply(path, 302, &[("Location", &to)], "");
        let acme = shop.installed("acme").await;
        assert_eq!(acme["failed"]["code"], code, "{to}");
        assert!(shop.versions("acme").is_empty() && shop.known().is_empty());
    }
    assert_eq!(other.asked("/"), 0);
    shop.registry.put(&long, pack("1.0.0"));
    shop.registry.reply(path, 302, &[("Location", &long)], "");
    let acme = shop.installed("acme").await;
    assert_eq!(acme["installed"]["version"], "1.0.0", "{acme}");
    assert_eq!(acme["failed"], json!(null));
}

#[tokio::test]
async fn a_download_should_be_stopped() {
    let mut shop = Shop::new();
    shop.registry.list(&[shop.registry.agent("1.0.0")]);
    shop.registry.make_slow("/acme-1.0.0.tar.gz");
    shop.look("agents");
    let mut socket = shop.server.connect().await;
    assert_eq!(shop.install("acme").status, 200);
    while shop.agent("acme")["job"]["total"].is_null() {
        socket.next_of("market").await;
    }
    assert_eq!(shop.agent("acme")["job"]["stage"], "downloads");
    // Only once at a time.
    assert_eq!(shop.install("acme").status, 409);
    shop.server.post("/market/agents/acme/stop", &json!({}));
    while !shop.agent("acme")["job"].is_null() {
        socket.next_of("market").await;
    }
    let acme = shop.agent("acme");
    assert_eq!(
        (&acme["failed"], &acme["installed"]),
        (&json!(null), &json!(null))
    );
    assert!(shop.versions("acme").is_empty());

    // The same when the server ends in the middle. The next one clears what is left.
    let mut socket = shop.server.connect().await;
    assert_eq!(shop.install("acme").status, 200);
    while shop.agent("acme")["job"]["total"].is_null() {
        socket.next_of("market").await;
    }
    assert_eq!(shop.versions("acme").len(), 1);
    shop.restart(&[], None);
    shop.has_versions("acme", 0).await;
    assert_eq!(shop.agent("acme")["installed"], json!(null));
    shop.registry.open_gate();
    assert!(shop.installed("acme").await["installed"].is_object());
}

#[tokio::test]
async fn only_what_the_user_saw_should_be_installed() {
    let shop = Shop::new();
    shop.registry.list(&[shop.registry.agent("1.0.0")]);
    shop.look("agents");
    let print = shop.agent("acme")["print"].clone();
    let mut other = shop.registry.agent("1.0.0");
    other["distribution"]["binary"][platform()]["args"] = json!(["--yolo"]);
    shop.registry.list(&[other]);
    shop.look("agents");
    let path = "/market/agents/acme/install";
    let answer = shop.server.try_post(path, &json!({ "print": print }));
    assert_eq!(answer.status, 409);
    assert_eq!(answer.json()["code"], "changed");
    assert_eq!(shop.registry.asked("/acme-1.0.0"), 0);
    let unknown = "/market/agents/nobody/install";
    assert_eq!(
        shop.server
            .try_post(unknown, &json!({ "print": "" }))
            .status,
        404
    );
}

const NPM: &str = r#"#!/bin/sh
here="$3"
printf '%s\n' "$*" > "$here/asked"
/usr/bin/env > "$here/environment"
[ -e "$HOME/broken" ] && { echo 'npm error 404 no such package' >&2; exit 1; }
/bin/mkdir -p "$here/node_modules/.bin" "$here/node_modules/@acme/cli"
echo '{ "version": "1.0.0", "bin": { "acme": "acme.js" } }' > "$here/node_modules/@acme/cli/package.json"
echo '{ "packages": { "node_modules/@acme/cli": { "hasInstallScript": true } } }' \
  > "$here/node_modules/.package-lock.json"
/bin/cp "$HOME/program" "$here/node_modules/.bin/acme"
"#;

#[tokio::test]
async fn a_package_should_be_installed_without_its_scripts() {
    let shop = Shop::new();
    shop.registry.list(&[json!({
        "id": "acme", "name": "Acme", "version": "1.0.0",
        "distribution": { "npx": { "package": "@acme/cli@1.0.0", "env": { "ACME_ACP": "1" } } },
    })]);
    shop.look("agents");
    assert_eq!(shop.agent("acme")["needs"], "node");
    assert_eq!(shop.install("acme").status, 409);

    shop.program("node", "#!/bin/sh\n");
    shop.program("npm", NPM);
    let data = shop.folder.path().join("data");
    std::fs::write(data.join("program"), script("npm")).unwrap();
    let mode = std::fs::Permissions::from_mode(0o755);
    std::fs::set_permissions(data.join("program"), mode).unwrap();
    std::fs::write(data.join("broken"), "").unwrap();
    assert_eq!(shop.agent("acme")["needs"], json!(null));
    let acme = shop.installed("acme").await;
    assert_eq!(acme["failed"]["code"], "npm");
    assert_eq!(acme["failed"]["printed"], "npm error 404 no such package");
    assert!(shop.versions("acme").is_empty());

    std::fs::remove_file(data.join("broken")).unwrap();
    let acme = shop.installed("acme").await;
    assert_eq!(acme["installed"]["skippedScripts"], true, "{acme}");
    let files = shop.versions("acme")[0].join("files");
    let asked = std::fs::read_to_string(files.join("asked")).unwrap();
    assert!(
        asked.contains("--ignore-scripts --")
            && asked.contains("--allow-git=none")
            && asked.trim_end().ends_with("-- @acme/cli@1.0.0")
    );
    let environment = std::fs::read_to_string(files.join("environment")).unwrap();
    assert!(!environment.contains("ADE_"), "{environment}");
    let mut chat = shop.chat("acme", "printenv").await;
    let said = text(&chat.done().await);
    assert!(
        said.contains("ACME_BUILD=npm") && said.contains("ACME_ACP=1"),
        "{said}"
    );
}

#[tokio::test]
async fn a_package_of_python_should_need_no_installation() {
    let shop = Shop::new();
    shop.registry.list(&[json!({
        "id": "acme", "name": "Acme", "version": "1.0.0",
        "distribution": { "uvx": { "package": "acme@1.0.0", "args": ["--no-images"] } },
    })]);
    shop.look("agents");
    assert_eq!(shop.agent("acme")["needs"], "uv");
    shop.program(
        "uvx",
        &script("uv").replace("exec", "export ASKED=\"$*\"\nshift\nexec"),
    );
    let acme = shop.installed("acme").await;
    assert_eq!(acme["installed"]["version"], "1.0.0", "{acme}");
    let mut chat = shop.chat("acme", "printenv").await;
    let said = text(&chat.done().await);
    assert!(said.contains("ASKED=acme==1.0.0 --no-images"), "{said}");
    shop.server.post("/market/agents/acme/remove", &json!({}));
    assert!(shop.known().is_empty());
}

#[tokio::test]
async fn the_file_of_the_user_should_come_first() {
    let mut shop = Shop::new();
    shop.registry.list(&[shop.registry.agent("1.0.0")]);
    shop.look("agents");
    shop.installed("acme").await;
    let file = shop.folder.path().join("agents.json");
    let agent = json!({ "name": "Mine", "command": fake_agent() });
    std::fs::write(&file, json!({ "acme": agent, "own": agent }).to_string()).unwrap();
    shop.restart(&["--agents", file.to_str().unwrap()], None);
    let list = shop.server.get("/agents").json();
    assert_eq!(list["agents"][0]["name"], "Mine");
    let acme = shop.agent("acme");
    assert_eq!(acme["ofFile"], true);
    assert_eq!(shop.page()["others"][0]["id"], "own");
    assert_eq!(shop.install("acme").status, 409);
}

#[tokio::test]
async fn a_server_with_a_given_token_should_install_nothing() {
    let mut shop = Shop::new();
    shop.registry.list(&[shop.registry.agent("1.0.0")]);
    shop.look("agents");
    shop.installed("acme").await;
    shop.restart(&[], Some(TOKEN));
    assert!(shop.known().is_empty());
    assert_eq!(shop.page()["canInstall"], false);
    assert_eq!(shop.install("acme").status, 409);
    // It isn't lost.
    shop.restart(&[], None);
    assert_eq!(shop.known(), ["acme"]);
}

#[tokio::test]
async fn a_picture_should_be_sent_once_and_go_with_its_agents() {
    let mut shop = Shop::new();
    let agents = |picture: &str| -> Vec<Value> {
        let icon = shop.registry.at(picture);
        let one = |number| {
            json!({
                "id": format!("a{number}"), "name": "A", "version": "1.0.0", "icon": icon,
            })
        };
        (0..600).map(one).collect()
    };
    let (first, second) = (agents("/one.svg"), agents("/two.svg"));
    let svg = format!("<svg>{}</svg>", " ".repeat(20_000));
    for path in ["/one.svg", "/two.svg"] {
        shop.registry.put(path, svg.clone());
    }
    let list = json!({ "agents": first });
    shop.registry.put("/registry.json", list.to_string());
    shop.look("agents");
    let page = shop.page();
    // The registry is not trusted to have a list of a good size.
    assert_eq!(page["agents"].as_array().unwrap().len(), 500);
    assert_eq!(page["leftOut"], 100);
    assert_eq!(page["agents"][0]["icon"], shop.registry.at("/one.svg"));
    assert_eq!(page["icons"].as_object().unwrap().len(), 1);
    let list = json!({ "agents": second });
    shop.registry.put("/registry.json", list.to_string());
    shop.look("agents");
    shop.registry.reply("/registry.json", 503, &[], "");
    shop.restart(&[], None);
    let page = shop.page();
    let icons = page["icons"].as_object().unwrap();
    assert!(icons.len() == 1 && icons.contains_key(&shop.registry.at("/two.svg")));
}
