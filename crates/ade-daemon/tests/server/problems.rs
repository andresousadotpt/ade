//! A disk that is almost full, with made-up sizes. `docs/problems.md` is the contract.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::agents::Home;
use crate::changes::repository;
use crate::phone_far::Two;
use crate::support::Socket;

const GB: u64 = 1_000_000_000;

/// Made-up disks, for the data and for the copies: which disk it is, and the free space.
struct Disks {
    _folder: tempfile::TempDir,
    file: PathBuf,
}

impl Disks {
    fn new() -> Self {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("disks.json");
        let _folder = folder;
        let disks = Self { _folder, file };
        disks.set([(1, 50 * GB), (1, 50 * GB)]);
        disks
    }

    fn set(&self, disks: [(u64, u64); 2]) {
        let disks = disks
            .map(|(device, free)| json!({ "device": device, "free": free, "total": 100 * GB }));
        let new = self.file.with_extension("new");
        std::fs::write(&new, json!(disks).to_string()).unwrap();
        std::fs::rename(new, &self.file).unwrap();
    }

    fn one(&self, free: u64) {
        self.set([(1, free), (1, free)]);
    }

    fn flags(&self) -> [&str; 2] {
        ["--disk-test", self.file.to_str().unwrap()]
    }
}

/// The next list of problems that is like this.
async fn hears(socket: &mut Socket, wanted: impl Fn(&Value) -> bool) -> Value {
    loop {
        let message = socket.next().await.unwrap();
        if message["type"] == "problems" && wanted(&message["problems"]) {
            return message["problems"].clone();
        }
    }
}

fn level(problems: &Value) -> &Value {
    &problems[0]["level"]
}

/// What an app hears first.
async fn first(home: &Home) -> Value {
    let mut socket = Socket::open(home.server.port, None).await.unwrap();
    let hello = json!({ "type": "hello", "token": home.server.token });
    socket.send(hello).await;
    let ready = socket.next().await.unwrap();
    assert_eq!(ready["type"], "ready");
    ready["problems"].clone()
}

fn space_used(folder: &Path) -> u64 {
    use std::os::unix::fs::MetadataExt;
    let mut sum = 0;
    for entry in std::fs::read_dir(folder).unwrap().flatten() {
        let about = entry.metadata().unwrap();
        sum += about.blocks() * 512;
        if about.is_dir() {
            sum += space_used(&entry.path());
        }
    }
    sum
}

#[tokio::test]
async fn a_full_disk_should_be_said_until_there_is_space_again() {
    let disks = Disks::new();
    let mut home = Home::with(&[], &disks.flags());
    assert_eq!(first(&home).await, json!([]));
    let mut app = home.server.connect().await;
    disks.one(3_200_000_000);
    let low = hears(&mut app, |all| level(all) == "warning").await;
    let since = low[0]["since"].as_i64().unwrap();
    assert_eq!(
        low,
        json!([{
            "id": "disk:data", "kind": "disk", "level": "warning", "since": since,
            "free": 3_200_000_000_u64, "total": 100 * GB, "holds": ["data", "copies"],
        }])
    );
    assert_eq!(first(&home).await, low);
    disks.one(640_000_000);
    let urgent = hears(&mut app, |all| level(all) == "urgent").await;
    assert_eq!(urgent[0]["since"], since);
    disks.one(5_500_000_000);
    let better = hears(&mut app, |all| level(all) == "warning").await;
    assert_eq!(better[0]["since"], since);

    // A restart doesn't make it a new one, and not one less.
    drop(app);
    home.restart();
    let mut app = home.server.connect().await;
    disks.one(5_400_000_000);
    let after = hears(&mut app, |all| all[0]["free"] == 5_400_000_000_u64).await;
    assert_eq!(after[0]["since"], since);
    disks.one(6_100_000_000);
    assert_eq!(hears(&mut app, |_| true).await, json!([]));
    disks.one(4_000_000_000);
    let again = hears(&mut app, |_| true).await;
    assert!(again[0]["since"].as_i64().unwrap() > since);
}

#[tokio::test]
async fn two_disks_should_be_two_problems() {
    let disks = Disks::new();
    let home = Home::with(&[], &disks.flags());
    let mut app = home.server.connect().await;
    disks.set([(1, 50 * GB), (2, GB / 2)]);
    let found = hears(&mut app, |_| true).await;
    let of = |one: &Value| {
        (
            one["id"].clone(),
            one["level"].clone(),
            one["holds"].clone(),
        )
    };
    assert_eq!(
        found.as_array().unwrap().iter().map(of).collect::<Vec<_>>(),
        [("disk:copies".into(), "urgent".into(), json!(["copies"]))]
    );
    disks.set([(1, 2 * GB), (2, GB / 2)]);
    let found = hears(&mut app, |_| true).await;
    assert_eq!(
        found.as_array().unwrap().iter().map(of).collect::<Vec<_>>(),
        [
            ("disk:data".into(), "warning".into(), json!(["data"])),
            ("disk:copies".into(), "urgent".into(), json!(["copies"])),
        ]
    );
    // A disk without an answer is no problem.
    std::fs::write(&disks.file, "nothing").unwrap();
    assert_eq!(hears(&mut app, |_| true).await, json!([]));
}

#[tokio::test]
async fn the_copies_should_say_how_much_space_they_use() {
    let home = Home::new(&[]);
    assert_eq!(
        home.server.get("/copies/space").json(),
        json!({ "count": 0, "bytes": 0 })
    );
    let other = Home::new(&[]);
    let folder = repository(&other);
    let body = json!({
        "agent": "fake", "folder": folder, "text": "hello", "worktree": true,
    });
    let mut chat = other.start_more(body).await;
    chat.done().await;
    let space = other.server.get("/copies/space").json();
    let all = other.server.get("/computer").json();
    assert_eq!(space["count"], 1);
    assert_eq!(space["bytes"], all["copies"][0]["bytes"]);
    let top = Path::new(all["copies"][0]["path"].as_str().unwrap());
    assert_eq!(space["bytes"], space_used(top));

    // Whoever deletes one sees at once that it helped.
    let body = json!({ "path": top, "lose": true });
    assert_eq!(other.server.post("/copies/remove", &body).status, 200);
    let none = json!({ "count": 0, "bytes": 0 });
    assert_eq!(other.server.get("/copies/space").json(), none);
}

#[tokio::test]
async fn a_phone_should_hear_it_from_both_servers() {
    let (near, far) = (Disks::new(), Disks::new());
    let two = Two::with(true, &near.flags(), &far.flags());
    let mut here = two.phone.socket().await;
    let mut there = two.phone.socket_at(&two.at("/ws")).await;
    far.one(3 * GB);
    let found = hears(&mut there, |_| true).await;
    assert_eq!(
        (level(&found), found[0]["free"].as_u64()),
        (&json!("warning"), Some(3 * GB))
    );
    near.one(GB / 2);
    assert_eq!(level(&hears(&mut here, |_| true).await), "urgent");
    for path in ["/copies/space".to_owned(), two.at("/copies/space")] {
        let answer = two.phone.get(&path);
        assert_eq!(answer.json(), json!({ "count": 0, "bytes": 0 }), "{path}");
    }
    // It can't see or delete them.
    for path in ["/computer", "/copies/remove"] {
        assert_eq!(two.phone.get(path).status, 404);
        assert_eq!(two.phone.get(&two.at(path)).status, 404);
    }
    let body = json!({ "path": "/a", "lose": true });
    let status = two.phone.post(&two.at("/copies/remove"), &body).status;
    assert_eq!(status, 404);
}

#[tokio::test]
async fn a_running_agent_should_say_how_much_memory_it_uses() {
    let home = Home::new(&[]);
    let found = home.server.get("/processes").json();
    assert_eq!(found["sessions"], json!({}));
    let own = found["ports"].as_array().unwrap();
    let own: Vec<_> = own.iter().filter(|port| port["own"] == true).collect();
    assert!(!own.is_empty() && own.iter().all(|port| port["open"] == false));
    let mut chat = home.start("hello").await;
    chat.done().await;
    let found = home.server.get("/processes").json();
    let used = found["sessions"][chat.session()["id"].as_str().unwrap()]
        .as_u64()
        .unwrap();
    assert!(used > 500_000, "{found}");
}
