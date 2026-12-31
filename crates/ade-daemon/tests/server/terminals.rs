//! Real terminals with real programs.

use std::path::Path;
use std::process::Command;
use std::time::Duration;

use crate::support::{Server, Socket};
use serde_json::json;
use tokio_tungstenite::tungstenite::Message;

const WINDOW: usize = 1024 * 1024;

fn is_alive(pid: &str) -> bool {
    Command::new("kill")
        .args(["-0", pid])
        .stderr(std::process::Stdio::null())
        .status()
        .unwrap()
        .success()
}

async fn assert_ends(pid: &str) {
    for _ in 0..100 {
        if !is_alive(pid) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(30)).await;
    }
    panic!("still running: {pid} {}", command_of(pid));
}

fn command_of(pid: &str) -> String {
    let listed = Command::new("ps")
        .args(["-o", "command=", "-p", pid])
        .output()
        .unwrap();
    String::from_utf8(listed.stdout).unwrap()
}

/// Starts a background program that ignores a polite request to end, and returns its number.
async fn start_stubborn_program(socket: &mut Socket, folder: &Path) -> String {
    let file = folder.join("pid");
    let _ = std::fs::remove_file(&file);
    socket
        .type_text(
            1,
            "(trap '' HUP TERM; while :; do sleep 0.2; done) & echo $! > pid; echo saved-$((1+1))\r",
        )
        .await;
    socket.read_until(1, "saved-2").await;
    let pid = std::fs::read_to_string(file).unwrap().trim().to_owned();
    assert!(is_alive(&pid));
    pid
}

#[tokio::test]
async fn shell_should_echo_run_commands_resize_and_exit() {
    let folder = tempfile::tempdir().unwrap();
    let server = Server::start(folder.path());
    let mut socket = server.connect().await;
    socket.open_terminal(1, "shell").await;
    socket.type_text(1, "echo olá-$((40+2))-日本\r").await;
    let output = socket.read_until(1, "olá-42-日本").await;
    assert!(output.contains("echo olá-$((40+2))"), "no echo: {output}");

    socket
        .send(json!({ "type": "term_resize", "termId": 1, "cols": 132, "rows": 50 }))
        .await;
    socket.type_text(1, "stty size\r").await;
    socket.read_until(1, "50 132").await;

    socket.type_text(1, "echo \"token=[$ADE_TOKEN]\"\r").await;
    socket.read_until(1, "token=[]").await;

    socket.type_text(1, "exit 7\r").await;
    let exit = socket.next_of("term_exit").await;
    assert_eq!(exit, json!({ "type": "term_exit", "termId": 1, "code": 7 }));

    // The number can be used again.
    socket.open_terminal(1, "shell").await;
    socket.type_text(1, "echo again-$((1+1))\r").await;
    socket.read_until(1, "again-2").await;
}

#[tokio::test]
async fn output_should_stop_at_1_mib_without_an_ack() {
    let folder = tempfile::tempdir().unwrap();
    let server = Server::start(folder.path());
    let mut socket = server.connect().await;
    socket.open_terminal(9, "flood").await;
    let quiet = Duration::from_millis(500);
    assert_eq!(socket.count_output(quiet).await, WINDOW);

    let ack = |bytes| json!({ "type": "term_ack", "termId": 9, "bytes": bytes });
    socket.send(ack(100_000)).await;
    assert_eq!(socket.count_output(quiet).await, 100_000);

    // The socket is still useful while the terminal waits.
    socket.send(json!({ "type": "ping", "id": 5 })).await;
    assert_eq!(socket.next_of("pong").await["id"], 5);

    // With an ack for each message, it keeps printing.
    socket.send(ack(WINDOW)).await;
    let mut count = 0;
    while count < 20 * WINDOW {
        if let Message::Binary(bytes) = socket.message().await.unwrap() {
            count += bytes.len() - 4;
            socket.send(ack(bytes.len() - 4)).await;
        }
    }
}

#[tokio::test]
async fn programs_should_end_with_the_terminal_the_socket_and_the_server() {
    let folder = tempfile::tempdir().unwrap();
    let mut server = Server::start(folder.path());

    let mut socket = server.connect().await;
    socket.open_terminal(1, "shell").await;
    let pid = start_stubborn_program(&mut socket, folder.path()).await;
    socket
        .send(json!({ "type": "term_close", "termId": 1 }))
        .await;
    assert_ends(&pid).await;

    socket.open_terminal(1, "shell").await;
    let pid = start_stubborn_program(&mut socket, folder.path()).await;
    server.post("/bench/drop", &json!({}));
    assert_ends(&pid).await;

    let mut socket = server.connect().await;
    socket.open_terminal(1, "shell").await;
    let pid = start_stubborn_program(&mut socket, folder.path()).await;
    server.signal("-TERM");
    assert!(server.child.wait().unwrap().success());
    // The server waits for its programs, so there is no need to wait here.
    assert!(!is_alive(&pid));
}

#[tokio::test]
async fn programs_should_end_when_the_server_is_killed() {
    let folder = tempfile::tempdir().unwrap();
    let mut server = Server::start(folder.path());
    let mut socket = server.connect().await;
    socket.open_terminal(1, "shell").await;
    socket.type_text(1, "echo pid=$$=; exec sleep 1000\r").await;
    socket.read_until(1, "pid=").await;
    let output = socket.read_until(1, "=\r\n").await;
    let pid = output.split('=').find(|part| part.parse::<u32>().is_ok());
    let pid = pid.unwrap_or_else(|| panic!("no process number in {output:?}"));
    // A shell that is just being replaced by `sleep` can lose the signal, so wait for `sleep`.
    while !command_of(pid).contains("sleep") {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    server.child.kill().unwrap();
    assert_ends(pid).await;
}

#[tokio::test]
async fn closing_should_not_run_a_command_that_is_not_finished() {
    let folder = tempfile::tempdir().unwrap();
    let server = Server::start(folder.path());
    let mut socket = server.connect().await;
    socket.open_terminal(1, "shell").await;
    socket.type_text(1, "echo rea''dy\r").await;
    socket.read_until(1, "ready").await;
    socket.type_text(1, "touch unwanted").await;
    socket.read_until(1, "unwanted").await;
    socket
        .send(json!({ "type": "term_close", "termId": 1 }))
        .await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert!(!folder.path().join("unwanted").exists());
}
