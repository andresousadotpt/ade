//! The program `ade` for the user's own terminal. It asks the server that runs on this computer,
//! and gets only the output of a command from it, after the filter. `docs/variables.md` is the contract.

use std::fs::File;
use std::io::{ErrorKind, IsTerminal, Read, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use clap::{Parser, Subcommand, ValueEnum};
use hmac::Mac;
use http_body_util::{BodyExt, Full, Limited};
use hyper::body::Bytes;
use hyper::{Request, Response, StatusCode};
use hyper_util::rt::TokioIo;
use rustix::termios::{LocalModes, OptionalActions, SpecialCodeIndex, tcgetattr, tcsetattr};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::signal::unix::{Signal, SignalKind, signal};
use zeroize::Zeroizing;

use crate::secret::{MAX_VALUE, Secret};
use crate::terminal;

/// The script `ade` starts the server's program with this word, and then its data folder.
pub const COMMAND: &str = "in-terminal";
/// Larger parts of an output are not from this server.
const MAX_PART: usize = 16 * 1024 * 1024;
/// How long the server can take to show that it is the right one.
const PATIENCE: Duration = Duration::from_secs(5);
/// Under so many characters, a value is not removed from the output of commands.
const SHORT: usize = 8;

#[derive(Parser)]
#[command(name = "ade", about = "Use the secrets of ADE in your own terminal")]
struct Ade {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Run a command with the secrets of this project. ADE asks you in the app first
    #[command(
        after_help = "ADE runs the command, without input, and removes the values from its output."
    )]
    Run {
        /// Use only this secret. Can be there several times
        #[arg(long, value_name = "NAME")]
        only: Vec<String>,
        #[arg(long, value_enum, default_value = "development")]
        environment: One,
        #[arg(last = true, required = true, value_name = "COMMAND")]
        command: Vec<String>,
    },
    /// Add a secret
    Secret {
        #[command(subcommand)]
        command: SecretCommand,
    },
}

#[derive(Subcommand)]
enum SecretCommand {
    /// Type a value, or send it through a pipe. Nothing shows it
    Set {
        name: String,
        /// For all projects, and not only for this one
        #[arg(long)]
        all_projects: bool,
        #[arg(long, value_enum, default_value = "development")]
        environment: OneOrBoth,
        /// A value does not belong here. This is only for a better error
        #[arg(hide = true, allow_hyphen_values = true, trailing_var_arg = true)]
        more: Vec<String>,
    },
}

#[derive(Clone, Copy, ValueEnum)]
enum One {
    Development,
    Staging,
}

#[derive(Clone, Copy, ValueEnum)]
enum OneOrBoth {
    Development,
    Staging,
    Both,
}

/// An error is for the user to read.
type Done<T> = Result<T, String>;

pub fn main(mut args: impl Iterator<Item = std::ffi::OsString>) -> ExitCode {
    let Some(data) = args.next().map(PathBuf::from) else {
        return fail("The data folder of ADE is missing. Start this with the script bin/ade");
    };
    let ade = Ade::parse_from(std::iter::once("ade".into()).chain(args));
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build();
    let runtime = match runtime {
        Ok(runtime) => runtime,
        Err(error) => return fail(&format!("ade cannot start: {error}")),
    };
    let done = runtime.block_on(async {
        match ade.command {
            Command::Run {
                only,
                environment,
                command,
            } => run(&data, only, environment, command).await,
            Command::Secret {
                command:
                    SecretCommand::Set {
                        name,
                        all_projects,
                        environment,
                        more,
                    },
            } => set(&data, name, all_projects, environment, &more).await,
        }
    });
    match done {
        Ok(code) => code,
        Err(problem) => fail(&problem),
    }
}

fn fail(problem: &str) -> ExitCode {
    say(problem);
    ExitCode::FAILURE
}

/// Standard output is only for the command.
fn say(text: &str) {
    let _ = writeln!(std::io::stderr(), "ade: {text}");
}

// ---- The server ----

/// Where the server is, from its file in the data folder.
#[derive(Deserialize)]
struct Server {
    port: u16,
    token: String,
}

fn server(data: &Path) -> Done<Server> {
    let about = std::fs::read(data.join(terminal::FILE));
    let about = about.map_err(
        |_| "ADE has not run on this computer yet, or runs no agents here. Open it first",
    )?;
    serde_json::from_slice(&about).map_err(|_| "ADE cannot be found. Open it again".to_owned())
}

type Connection = hyper::client::conn::http1::SendRequest<Full<Bytes>>;

fn request(port: u16, path: &str, body: &str) -> Done<Request<Full<Bytes>>> {
    Request::post(path)
        .header("host", format!("127.0.0.1:{port}"))
        .header("content-type", "application/json")
        .body(Full::new(Bytes::copy_from_slice(body.as_bytes())))
        .map_err(|_| "ADE cannot be asked this".to_owned())
}

/// Connects to the server that wrote the file. It may have crashed, and something else can have its
/// port. So nothing private goes out before it has shown that it knows the token.
async fn connect(server: &Server) -> Done<Connection> {
    let gone = |_| "ADE is not running. Open it first".to_owned();
    let stream = tokio::net::TcpStream::connect(("127.0.0.1", server.port));
    let stream = stream.await.map_err(gone)?;
    let connecting = hyper::client::conn::http1::handshake(TokioIo::new(stream));
    let (mut sender, connection) = connecting.await.map_err(broken)?;
    tokio::spawn(connection);
    let nonce = crate::random_hex::<32>().map_err(|error| error.to_string())?;
    let hello = json!({ "nonce": nonce }).to_string();
    let hello = request(server.port, "/terminal/hello", &hello)?;
    let answer = sender.send_request(hello).await.map_err(broken)?;
    let answer = Limited::new(answer.into_body(), 1024).collect().await;
    let answer: Option<Value> = answer
        .ok()
        .and_then(|answer| serde_json::from_slice(&answer.to_bytes()).ok());
    let proof = answer
        .as_ref()
        .and_then(|answer| answer["proof"].as_str())
        .and_then(crate::unhex);
    let right = proof.is_some_and(|proof: [u8; 32]| {
        let wanted = terminal::proof(&server.token, &nonce);
        wanted.verify_slice(&proof).is_ok()
    });
    if !right {
        return Err("ADE is not running, and something else has its port. Open ADE".to_owned());
    }
    Ok(sender)
}

fn broken(_: hyper::Error) -> String {
    "The connection to ADE broke".to_owned()
}

async fn ask(
    data: &Path,
    path: &str,
    body: Zeroizing<String>,
) -> Done<Response<hyper::body::Incoming>> {
    let server = server(data)?;
    let connecting = tokio::time::timeout(PATIENCE, connect(&server)).await;
    let mut sender = connecting.map_err(|_| "ADE does not answer. Open it again")??;
    // On the same connection, so to the same program.
    let mut request = request(server.port, path, &body)?;
    let token = format!("Bearer {}", server.token).parse();
    let token = token.map_err(|_| "ADE cannot be found. Open it again".to_owned())?;
    request.headers_mut().insert("authorization", token);
    let answer = sender.send_request(request).await.map_err(broken)?;
    if answer.status() == StatusCode::OK {
        return Ok(answer);
    }
    if answer.status() == StatusCode::UNAUTHORIZED {
        return Err("ADE has started again. Try once more".to_owned());
    }
    let body = answer.into_body().collect().await.map_err(broken)?;
    let problem: Option<Value> = serde_json::from_slice(&body.to_bytes()).ok();
    let problem = problem
        .as_ref()
        .and_then(|problem| problem["error"].as_str());
    Err(problem.unwrap_or("ADE did not understand this").to_owned())
}

fn here() -> Done<String> {
    let folder = std::env::current_dir();
    let folder = folder.map_err(|error| format!("This folder cannot be found: {error}"))?;
    let text = folder.into_os_string().into_string();
    text.map_err(|_| "ADE cannot use this folder, because its path is not text".to_owned())
}

// ---- ade run ----

async fn run(
    data: &Path,
    only: Vec<String>,
    environment: One,
    command: Vec<String>,
) -> Done<ExitCode> {
    let environment = match environment {
        One::Development => "development",
        One::Staging => "staging",
    };
    let body = json!({
        "folder": here()?,
        "command": command,
        "only": only,
        "environment": environment,
    });
    let answer = ask(data, "/terminal/run", Zeroizing::new(body.to_string())).await?;
    let mut parts = Parts {
        body: answer.into_body(),
        held: Vec::new(),
    };
    loop {
        let (kind, content) = parts.next().await?;
        match kind {
            1 => say(&String::from_utf8_lossy(&content)),
            2 => pass_on(std::io::stdout().lock(), &content)?,
            3 => pass_on(std::io::stderr().lock(), &content)?,
            4 => {
                let end: Value = serde_json::from_slice(&content).unwrap_or_default();
                let code = end["code"]
                    .as_i64()
                    .and_then(|code| u8::try_from(code).ok());
                return match code {
                    Some(code) => Ok(ExitCode::from(code)),
                    None => Err("A signal ended the command".to_owned()),
                };
            }
            _ => return Err(String::from_utf8_lossy(&content).into_owned()),
        }
    }
}

/// When nobody reads the output any more, there is no reason to go on.
fn pass_on(mut out: impl Write, content: &[u8]) -> Done<()> {
    let written = out.write_all(content).and_then(|()| out.flush());
    written.map_err(|error| match error.kind() {
        ErrorKind::BrokenPipe => "Nobody reads the output any more".to_owned(),
        _ => format!("The output cannot be written: {error}"),
    })
}

/// The answer of the server, part by part.
struct Parts {
    body: hyper::body::Incoming,
    held: Vec<u8>,
}

impl Parts {
    async fn next(&mut self) -> Done<(u8, Vec<u8>)> {
        loop {
            if let Some((head, rest)) = self.held.split_first_chunk::<5>() {
                let length = u32::from_be_bytes([head[1], head[2], head[3], head[4]]) as usize;
                if length > MAX_PART {
                    return Err("ADE gave an answer that cannot be read".to_owned());
                }
                if rest.len() >= length {
                    let part = (head[0], rest[..length].to_vec());
                    self.held.drain(..5 + length);
                    return Ok(part);
                }
            }
            match self.body.frame().await {
                Some(Ok(frame)) => {
                    if let Ok(data) = frame.into_data() {
                        self.held.extend_from_slice(&data);
                    }
                }
                _ => return Err("ADE has stopped, and the command with it".to_owned()),
            }
        }
    }
}

// ---- ade secret set ----

async fn set(
    data: &Path,
    name: String,
    all_projects: bool,
    environment: OneOrBoth,
    more: &[String],
) -> Done<ExitCode> {
    if !more.is_empty() {
        return Err(
            "Write only the name. ADE then asks for the value. Your shell keeps a value that is \
             in a command in its history, so delete that line there"
                .to_owned(),
        );
    }
    // Before someone types a value for nothing.
    server(data)?;
    // From the first key on, a signal has to give the terminal back before it ends this.
    let typed = std::io::stdin().is_terminal();
    let mut signals = typed.then(Signals::listen).transpose()?;
    let value = match &mut signals {
        Some(signals) => {
            let terminal = File::options().read(true).write(true).open("/dev/tty");
            type_value(&name, terminal.map_err(terminal_problem)?, signals).await?
        }
        None => read_value()?,
    };
    value.check()?;
    let environment = match environment {
        OneOrBoth::Development => json!("development"),
        OneOrBoth::Staging => json!("staging"),
        OneOrBoth::Both => Value::Null,
    };
    let rest = json!({
        "folder": here()?,
        "name": name,
        "allProjects": all_projects,
        "environment": environment,
    })
    .to_string();
    // Only this text has the value in it, and it is wiped.
    let mut body = Zeroizing::new(String::with_capacity(
        rest.len() + 6 * value.reveal().len() + 16,
    ));
    body.push_str(&rest[..rest.len() - 1]);
    body.push_str(",\"value\":\"");
    for c in value.reveal().chars() {
        match c {
            '"' | '\\' => body.extend(['\\', c]),
            c if c < ' ' => body.push_str(&format!("\\u{:04x}", u32::from(c))),
            c => body.push(c),
        }
    }
    body.push_str("\"}");
    tokio::select! {
        saved = ask(data, "/terminal/secret", body) => drop(saved?),
        number = Signals::next(&mut signals) => std::process::exit(128 + number),
    }
    say(&format!("Saved {name}"));
    if value.reveal().chars().count() < SHORT {
        say(
            "The value is under 8 characters, so ADE does not remove it from the output of commands",
        );
    }
    if ["sk_live_", "rk_live_"]
        .iter()
        .any(|live| value.reveal().starts_with(live))
    {
        say(
            "This looks like a live key. Commands of agents that you approve could move real money with it. Use a test key",
        );
    }
    Ok(ExitCode::SUCCESS)
}

/// What would end this program. While it listens, nothing else ends it.
struct Signals {
    terminate: Signal,
    hangup: Signal,
    interrupt: Signal,
}

impl Signals {
    fn listen() -> Done<Self> {
        let listen = |kind| signal(kind).map_err(terminal_problem);
        Ok(Self {
            terminate: listen(SignalKind::terminate())?,
            hangup: listen(SignalKind::hangup())?,
            interrupt: listen(SignalKind::interrupt())?,
        })
    }

    /// The number of the next one. Never, when nothing listens.
    async fn next(signals: &mut Option<Self>) -> i32 {
        match signals {
            Some(signals) => signals.one().await,
            None => std::future::pending().await,
        }
    }

    async fn one(&mut self) -> i32 {
        tokio::select! {
            _ = self.terminate.recv() => 15,
            _ = self.hangup.recv() => 1,
            _ = self.interrupt.recv() => 2,
        }
    }
}

fn terminal_problem(error: std::io::Error) -> String {
    format!("The terminal cannot be used: {error}")
}

/// From a pipe.
fn read_value() -> Done<Secret> {
    let input = std::io::stdin();
    let mut bytes = Zeroizing::new(Vec::with_capacity(MAX_VALUE + 3));
    let read = input
        .lock()
        .take(MAX_VALUE as u64 + 3)
        .read_to_end(&mut bytes);
    read.map_err(|error| format!("The value cannot be read: {error}"))?;
    // Nearly every program ends its output with a new line.
    let text = bytes.strip_suffix(b"\n").unwrap_or(&bytes);
    let text = text.strip_suffix(b"\r").unwrap_or(text);
    secret(text)
}

fn secret(text: &[u8]) -> Done<Secret> {
    let text = std::str::from_utf8(text).map_err(|_| "The value is not text")?;
    Ok(Secret::new(text.to_owned()))
}

/// Gives the terminal back as it was, also when something goes wrong.
struct Hidden {
    terminal: File,
    before: rustix::termios::Termios,
}

impl Drop for Hidden {
    fn drop(&mut self) {
        let _ = self.terminal.write_all(b"\x1b[?2004l\r\n");
        // What was pasted after the end goes away. Otherwise the shell would run it, and keep it
        // in its history.
        let _ = tcsetattr(&self.terminal, OptionalActions::Flush, &self.before);
    }
}

/// Reads a value key by key, because a terminal gives at most 4,096 characters of a line. A text
/// that is pasted can have several lines.
async fn type_value(name: &str, terminal: File, signals: &mut Signals) -> Done<Secret> {
    let problem = terminal_problem;
    let before = tcgetattr(&terminal).map_err(|error| problem(error.into()))?;
    let mut hidden = before.clone();
    hidden.local_modes -=
        LocalModes::ECHO | LocalModes::ICANON | LocalModes::ISIG | LocalModes::IEXTEN;
    hidden.special_codes[SpecialCodeIndex::VMIN] = 1;
    hidden.special_codes[SpecialCodeIndex::VTIME] = 0;
    tcsetattr(&terminal, OptionalActions::Flush, &hidden).map_err(|error| problem(error.into()))?;
    let mut shown = Hidden {
        terminal: terminal.try_clone().map_err(problem)?,
        before,
    };
    let ask = format!("Value of {name} (hidden): \x1b[?2004h");
    shown.terminal.write_all(ask.as_bytes()).map_err(problem)?;
    let number = tokio::select! {
        read = tokio::task::spawn_blocking(move || read_keys(terminal)) => {
            return read.map_err(|error| problem(error.into()))?.map_err(problem)?;
        }
        number = signals.one() => number,
    };
    drop(shown);
    // The other thread still waits for a key, and nothing can wake it.
    std::process::exit(128 + number)
}

/// The value, or why there is none. The outer error is one of the terminal.
fn read_keys(mut terminal: File) -> std::io::Result<Done<Secret>> {
    let mut keys = Keys::default();
    let mut piece = Zeroizing::new([0; 1024]);
    loop {
        let count = match terminal.read(&mut *piece) {
            Err(error) if error.kind() == ErrorKind::Interrupted => continue,
            read => read?,
        };
        if count == 0 {
            return Ok(Err("Cancelled".to_owned()));
        }
        for &byte in &piece[..count] {
            match keys.press(byte) {
                Pressed::More => {}
                Pressed::Done => return Ok(secret(&keys.value)),
                Pressed::Cancelled => return Ok(Err("Cancelled".to_owned())),
                Pressed::Full => return Ok(Err("The value is longer than 32 KiB".to_owned())),
            }
        }
    }
}

#[derive(Debug, PartialEq)]
enum Pressed {
    More,
    Done,
    Cancelled,
    Full,
}

/// What was typed so far.
struct Keys {
    value: Zeroizing<Vec<u8>>,
    /// A control sequence that is not complete yet.
    sequence: Vec<u8>,
    pasting: bool,
}

impl Default for Keys {
    fn default() -> Self {
        Self {
            // Never grows, because growing would leave a copy behind.
            value: Zeroizing::new(Vec::with_capacity(MAX_VALUE + 1)),
            sequence: Vec::new(),
            pasting: false,
        }
    }
}

impl Keys {
    fn press(&mut self, byte: u8) -> Pressed {
        const ESCAPE: u8 = 0x1b;
        if !self.sequence.is_empty() {
            self.sequence.push(byte);
            let is_start = self.sequence.len() == 2;
            // Such as an arrow key, or the marks around a text that is pasted.
            if (is_start && byte != b'[' && byte != b'O')
                || (!is_start && (0x40..0x7f).contains(&byte))
            {
                match &self.sequence[1..] {
                    b"[200~" => self.pasting = true,
                    b"[201~" => self.pasting = false,
                    _ => {}
                }
                self.sequence.clear();
            }
            return Pressed::More;
        }
        match byte {
            ESCAPE => self.sequence.push(byte),
            // A terminal writes a new line of a pasted text as the key Enter.
            b'\r' if self.pasting => return self.add(b'\n'),
            b'\r' | b'\n' if !self.pasting => return Pressed::Done,
            // Ctrl+C, and Ctrl+D when nothing was typed.
            3 => return Pressed::Cancelled,
            4 if self.value.is_empty() => return Pressed::Cancelled,
            4 => return Pressed::Done,
            // Ctrl+U
            21 => self.value.clear(),
            8 | 127 => {
                while let Some(last) = self.value.pop()
                    && (0x80..0xc0).contains(&last)
                {}
            }
            _ => return self.add(byte),
        }
        Pressed::More
    }

    fn add(&mut self, byte: u8) -> Pressed {
        if self.value.len() == MAX_VALUE {
            return Pressed::Full;
        }
        self.value.push(byte);
        Pressed::More
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn typed(keys: &[u8]) -> (String, Pressed) {
        let mut all = Keys::default();
        let mut last = Pressed::More;
        for &key in keys {
            last = all.press(key);
            if last != Pressed::More {
                break;
            }
        }
        (String::from_utf8(all.value.to_vec()).unwrap(), last)
    }

    #[test]
    fn keys_should_work_as_in_a_field() {
        let done = |text: &str| (text.to_owned(), Pressed::Done);
        assert_eq!(typed(b"made-up\r"), done("made-up"));
        assert_eq!(typed("olá\u{7f}\u{7f}x\n".as_bytes()), done("ox"));
        assert_eq!(typed(b"wrong\x15right\r"), done("right"));
        // Arrow keys are no part of the value.
        assert_eq!(typed(b"a\x1b[D\x1b[1;5Cb\x1bOPc\r"), done("abc"));
        assert_eq!(typed(b"made\x03").1, Pressed::Cancelled);
        assert_eq!(typed(b"\x04").1, Pressed::Cancelled);
    }

    #[test]
    fn a_pasted_text_should_keep_its_lines() {
        let pasted = b"\x1b[200~-----BEGIN-----\rabc=\n-----END-----\r\x1b[201~\r";
        let expected = "-----BEGIN-----\nabc=\n-----END-----\n";
        assert_eq!(typed(pasted), (expected.to_owned(), Pressed::Done));
    }

    #[test]
    fn a_value_should_have_a_limit() {
        let long = vec![b'x'; MAX_VALUE + 1];
        assert_eq!(typed(&long).1, Pressed::Full);
    }
}
