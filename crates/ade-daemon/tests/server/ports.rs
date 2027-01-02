//! The ways of the browser beside the chat to ports of a server. `docs/beside-the-chat.md` is the
//! contract.

use std::io::{ErrorKind, Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::thread::{self, JoinHandle};

use crate::phones::{connect, home};
use crate::servers::{allow, pass, two};
use crate::support::{PATIENCE, Server, TOKEN};

const KIND: &str = "ade-port";
/// More than fits into what the system keeps on the way.
const MUCH: usize = 8 * 1024 * 1024;

/// Sends a request for a way with these headers. Gives the status, and the connection behind it.
fn ask(door: u16, path: &str, headers: &[(&str, &str)]) -> (u16, TcpStream) {
    let mut stream = TcpStream::connect(("127.0.0.1", door)).unwrap();
    stream.set_read_timeout(Some(PATIENCE)).unwrap();
    let mut request = format!("GET {path} HTTP/1.1\r\n");
    for (name, value) in headers {
        request.push_str(&format!("{name}: {value}\r\n"));
    }
    stream
        .write_all(format!("{request}\r\n").as_bytes())
        .unwrap();
    let mut head = Vec::new();
    while !head.ends_with(b"\r\n\r\n") {
        let mut byte = [0];
        stream.read_exact(&mut byte).unwrap();
        head.push(byte[0]);
    }
    let head = String::from_utf8(head).unwrap();
    (head.split(' ').nth(1).unwrap().parse().unwrap(), stream)
}

fn way(door: u16, port: u16, token: &str) -> (u16, TcpStream) {
    let token = format!("Bearer {token}");
    let headers = [
        ("Host", "127.0.0.1"),
        ("Connection", "upgrade"),
        ("Upgrade", KIND),
        ("Authorization", token.as_str()),
    ];
    ask(door, &format!("/port/{port}"), &headers)
}

/// A program that gives each new connection to `talk`.
fn program(address: &str, talk: impl Fn(TcpStream) + Send + 'static) -> u16 {
    let listener = TcpListener::bind((address, 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    thread::spawn(move || {
        for stream in listener.incoming() {
            talk(stream.unwrap());
        }
    });
    port
}

/// Says everything back, in capitals.
fn echo(mut stream: TcpStream) {
    thread::spawn(move || {
        let mut piece = [0; 1024];
        while let Ok(read @ 1..) = stream.read(&mut piece) {
            piece[..read].make_ascii_uppercase();
            let _ = stream.write_all(&piece[..read]);
        }
    });
}

fn says(stream: &mut TcpStream, text: &str) {
    stream.write_all(text.as_bytes()).unwrap();
    let mut answer = vec![0; text.len()];
    stream.read_exact(&mut answer).unwrap();
    assert_eq!(answer, text.to_ascii_uppercase().as_bytes());
}

/// Waits for the end. A way that stays open is an error of time.
fn is_over(stream: &mut TcpStream) -> bool {
    match stream.read(&mut [0]) {
        Ok(read) => read == 0,
        Err(error) => error.kind() == ErrorKind::ConnectionReset,
    }
}

#[test]
fn bytes_should_go_both_ways_to_ipv4_and_ipv6() {
    let folder = tempfile::tempdir().unwrap();
    let server = Server::start(folder.path());
    for address in ["127.0.0.1", "::1"] {
        let port = program(address, echo);
        let (status, mut way) = way(server.port, port, TOKEN);
        assert_eq!(status, 101);
        says(&mut way, "hello");
        says(&mut way, "and again");
    }
}

#[test]
fn one_side_should_be_able_to_end_first() {
    let folder = tempfile::tempdir().unwrap();
    let server = Server::start(folder.path());
    // Answers when everything was said, as some programs do.
    let counts = program("127.0.0.1", |mut stream| {
        let mut all = Vec::new();
        stream.read_to_end(&mut all).unwrap();
        stream.write_all(&all.len().to_be_bytes()).unwrap();
    });
    let (_, mut first) = way(server.port, counts, TOKEN);
    first.write_all(&vec![7; MUCH]).unwrap();
    first.shutdown(Shutdown::Write).unwrap();
    let mut answer = Vec::new();
    first.read_to_end(&mut answer).unwrap();
    assert_eq!(answer, MUCH.to_be_bytes());
    // And the other way round.
    let (done, left) = std::sync::mpsc::channel();
    let talks = program("127.0.0.1", move |mut stream| {
        stream.write_all(&vec![7; MUCH]).unwrap();
        stream.shutdown(Shutdown::Write).unwrap();
        let mut rest = String::new();
        stream.read_to_string(&mut rest).unwrap();
        done.send(rest).unwrap();
    });
    let (_, mut second) = way(server.port, talks, TOKEN);
    let mut answer = Vec::new();
    second.read_to_end(&mut answer).unwrap();
    assert_eq!(answer.len(), MUCH);
    second.write_all(b"thanks").unwrap();
    drop(second);
    assert_eq!(left.recv_timeout(PATIENCE).unwrap(), "thanks");
}

#[test]
fn a_way_should_need_the_token_and_the_right_question() {
    let folder = tempfile::tempdir().unwrap();
    let server = Server::start(folder.path());
    let port = program("127.0.0.1", |_| panic!("somebody came"));
    for wrong in ["", "x", &TOKEN[1..]] {
        assert_eq!(way(server.port, port, wrong).0, 401);
    }
    let token = format!("Bearer {TOKEN}");
    let auth = ("Authorization", token.as_str());
    let (host, upgrade) = (("Host", "127.0.0.1"), ("Upgrade", KIND));
    let path = format!("/port/{port}");
    let wrong: [(u16, &[(&str, &str)]); 5] = [
        (426, &[host, auth]),
        (426, &[host, auth, ("Upgrade", "websocket")]),
        (403, &[("Host", "example.com"), auth, upgrade]),
        (
            403,
            &[host, auth, upgrade, ("Origin", "http://localhost:3000")],
        ),
        (403, &[host, auth, upgrade, ("Origin", "null")]),
    ];
    for (status, headers) in wrong {
        assert_eq!(ask(server.port, &path, headers).0, status, "{headers:?}");
    }
    for path in ["/port/0", "/port/65536", "/port/x", "/port/-1"] {
        let (status, _) = ask(server.port, path, &[host, auth, upgrade]);
        assert!((400..500).contains(&status), "{path}: {status}");
    }
    // Nobody listens there any more.
    let gone = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = gone.local_addr().unwrap().port();
    drop(gone);
    assert_eq!(way(server.port, port, TOKEN).0, 502);
}

#[tokio::test]
async fn the_doors_of_ade_should_be_closed() {
    let [mac, hetzner] = two().await;
    let server = hetzner.server();
    let pass = pass(&mac, &hetzner);
    for port in [server.port, hetzner.port] {
        assert_eq!(way(server.port, port, TOKEN).0, 403);
        assert_eq!(way(hetzner.port, port, &pass).0, 403);
    }
    let (_folder, home) = home();
    let phones = home.server.ready["phonePort"].as_u64().unwrap();
    let phones = phones.try_into().unwrap();
    assert_eq!(way(home.server.port, phones, &home.server.token).0, 403);
}

#[test]
fn a_phone_and_a_client_should_have_no_ways() {
    let port = program("127.0.0.1", |_| panic!("somebody came"));
    let (_folder, home) = home();
    let phone = connect(&home.server, "phone");
    assert_eq!(phone.get(&format!("/port/{port}")).status, 404);
    let folder = tempfile::tempdir().unwrap();
    let client = Server::start_with(folder.path(), &["--client"], Some(TOKEN));
    assert_eq!(way(client.port, port, TOKEN).0, 409);
}

#[tokio::test]
async fn a_way_should_end_with_the_yes_of_the_user() {
    let [mac, hetzner] = two().await;
    let port = program("127.0.0.1", echo);
    let first = pass(&mac, &hetzner);
    assert_eq!(way(hetzner.port, port, TOKEN).0, 401);
    assert_eq!(way(hetzner.server().port, port, &first).0, 401);
    let (status, mut open) = way(hetzner.port, port, &first);
    assert_eq!(status, 101);
    says(&mut open, "hello");
    allow(&hetzner, &mac.id(), false);
    assert!(is_over(&mut open));
    assert_eq!(way(hetzner.port, port, &first).0, 401);
}

#[test]
fn many_ways_should_end_the_quiet_ones() {
    let folder = tempfile::tempdir().unwrap();
    let server = Server::start(folder.path());
    let port = program("127.0.0.1", echo);
    let mut first = way(server.port, port, TOKEN).1;
    let mut second = way(server.port, port, TOKEN).1;
    says(&mut second, "hello");
    let mut all: Vec<_> = (0..62).map(|_| way(server.port, port, TOKEN).1).collect();
    says(&mut first, "still here");
    all.push(way(server.port, port, TOKEN).1);
    assert!(is_over(&mut second));
    says(&mut first, "also now");
    says(all.last_mut().unwrap(), "hello");
}

#[test]
fn a_server_that_stops_should_not_wait_for_a_way() {
    let folder = tempfile::tempdir().unwrap();
    let mut server = Server::start(folder.path());
    let port = program("127.0.0.1", echo);
    let mut open = way(server.port, port, TOKEN).1;
    says(&mut open, "hello");
    server.signal("-TERM");
    let waits: JoinHandle<_> = thread::spawn(move || is_over(&mut open));
    assert!(waits.join().unwrap());
    assert!(server.child.wait().unwrap().success());
}

/// A program that is busy: it takes no connection any more, and the system doesn't answer for it.
async fn busy() -> (u16, Vec<tokio::net::TcpStream>, tokio::net::TcpListener) {
    let socket = tokio::net::TcpSocket::new_v4().unwrap();
    socket.bind("127.0.0.1:0".parse().unwrap()).unwrap();
    let listener = socket.listen(0).unwrap();
    let address = listener.local_addr().unwrap();
    let mut waits = Vec::new();
    while let Ok(stream) = tokio::time::timeout(
        std::time::Duration::from_millis(300),
        tokio::net::TcpStream::connect(address),
    )
    .await
    {
        waits.push(stream.unwrap());
    }
    (address.port(), waits, listener)
}

/// Asks for a way, and doesn't wait for the answer.
fn begin(door: u16, port: u16) -> TcpStream {
    let mut stream = TcpStream::connect(("127.0.0.1", door)).unwrap();
    let request = format!(
        "GET /port/{port} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: upgrade\r\nUpgrade: {KIND}\r\nAuthorization: Bearer {TOKEN}\r\n\r\n"
    );
    stream.write_all(request.as_bytes()).unwrap();
    stream
}

/// How many connections to this port wait for an answer now.
fn waiting(port: u16) -> usize {
    let all = std::fs::read_to_string("/proc/net/tcp").unwrap();
    let to = format!("0100007F:{port:04X}");
    let waits = |line: &&str| {
        let mut parts = line.split_whitespace().skip(2);
        parts.next() == Some(to.as_str()) && parts.next() == Some("02")
    };
    all.lines().filter(waits).count()
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn an_app_that_gives_up_should_leave_no_place_behind() {
    let folder = tempfile::tempdir().unwrap();
    let server = Server::start(folder.path());
    let (port, _waits, _listener) = busy().await;
    let works = program("127.0.0.1", echo);
    let (_, mut first) = way(server.port, works, TOKEN);
    says(&mut first, "hello");
    let gives_up: Vec<_> = (0..63).map(|_| begin(server.port, port)).collect();
    let end = std::time::Instant::now() + PATIENCE;
    while waiting(port) < 63 && std::time::Instant::now() < end {
        thread::sleep(std::time::Duration::from_millis(20));
    }
    drop(gives_up);
    while waiting(port) > 0 && std::time::Instant::now() < end {
        thread::sleep(std::time::Duration::from_millis(20));
    }
    assert_eq!(waiting(port), 0);
    // Only one is open now, so there is room for another one.
    let (status, mut second) = way(server.port, works, TOKEN);
    assert_eq!(status, 101);
    says(&mut second, "hello");
    first.write_all(b"still here").unwrap();
    assert!(
        !is_over(&mut first),
        "a way that works was ended for ones that are gone"
    );
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn a_flood_should_open_no_more_than_there_are_places() {
    let folder = tempfile::tempdir().unwrap();
    let server = Server::start(folder.path());
    let (port, _waits, _listener) = busy().await;
    let _all: Vec<_> = (0..200).map(|_| begin(server.port, port)).collect();
    let end = std::time::Instant::now() + std::time::Duration::from_secs(2);
    let mut most = 0;
    while std::time::Instant::now() < end {
        most = most.max(waiting(port));
        thread::sleep(std::time::Duration::from_millis(20));
    }
    // One that has to go can still be there for a moment.
    assert!(most <= 72, "{most} connections at once");
}
