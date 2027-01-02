//! A pretend agent for tests. It speaks ACP version 1 over standard input and output, and it copies
//! the habits of several real agents. It uses no account, and no network except for the tool server
//! that it gets from ADE. It changes no file except with `write`.
//!
//! Build it with `cargo build --example fake_agent`. It is then `target/debug/examples/fake_agent`.
//! An `--agents` file for it:
//!
//! ```json
//! {
//!   "fake": {
//!     "name": "Pretend",
//!     "command": "/path/to/target/debug/examples/fake_agent",
//!     "args": [],
//!     "askMode": "ask"
//!   }
//! }
//! ```
//!
//! It has the modes `ask` and `auto`, and starts in `auto`. Without `askMode`, it stays there. It
//! asks for approval in both, because the prompt decides that.
//!
//! It also offers the models `small` (at the start), `large`, `loose` and `broken`, in two groups, and
//! the effort `low` or `medium`, or also `high` with `large`. `loose` brings the mode `auto`, and it
//! refuses `broken`. It remembers none of this after a restart.
//!
//! **The first word of the prompt picks what it does:**
//!
//! | Word | What happens |
//! | --- | --- |
//! | `hello` | Streams a short Markdown text in small pieces |
//! | `tools` | Text, then reads `src/main.rs`, then edits it, then text. No text has a `messageId` |
//! | `messages` | Two messages, `first` and `second`, that only their `messageId` tells apart |
//! | `ask` | Asks before it runs `cargo test --workspace`. Options: `allow-once`, `allow-always`, `reject` |
//! | `ask-edit` | Asks before it changes `src/main.rs`, with a diff |
//! | `ask-later` | Like `ask-edit`, but the diffs are only in the earlier tool call: two for one file, and a second file without any |
//! | `runs` | Each further line is a command that it runs: `0 pnpm test` with its exit code, `-` without one, or `edit x` for a change |
//! | `meta-output` | Runs a command whose output comes only in `_meta`, in pieces, with exit code 3 |
//! | `whole-file` | Edits one line, and sends the whole file of 2,000 lines as the diff at the end |
//! | `surprise` | A tool that it first mentions when it is done, and then once more |
//! | `switch` | Changes its own mode to `auto` during the turn |
//! | `ask-two` | Asks for two commands at once, `git status` and `git push`, and waits for both answers |
//! | `long` | Asks for a command of about 60 KB. Its last line is `echo the-end` |
//! | `hidden` | Asks for a command with a right-to-left mark and a control character |
//! | `withdraw` | Asks, and takes the question back after 300 ms |
//! | `slow` | Streams a piece of text every 50 ms until it is stopped, for at most 60 s |
//! | `slow MS` | The same, and ends well after that many milliseconds |
//! | `background FILE ask\|helper\|compact\|alive REST` | Does REST as its turn. Something in the background goes on, and acts when `FILE.go` is there. `compact` ends when `FILE.end` is there |
//! | `work N` | Text, then N tool calls that read files, then text. For folding |
//! | `work N slow` | The same, and then like `slow` instead of the last text |
//! | `plan` | A plan of five steps, which it completes one after the other, and then text |
//! | `plan-slow` | The same plan, at the third step, and then like `slow` |
//! | `image` `image N` | Shows one or N images in a row, and then text. They are real PNG files in several shapes |
//! | `tool-image` | A tool whose result is text and two images, one as data and one as a `data:` link |
//! | `image-link URI` | Links to an image at this address or path |
//! | `image-bad` | Shows image data that is broken |
//! | `blocks` | Answers with the parts of the prompt: each text, and the type and size of each image |
//! | `compact` | Makes its context smaller, from 367,000 tokens to 19,900, with a summary of three pieces |
//! | `compact bare` `compact fails` `compact cancels` | The same without sizes or a summary, or with that end |
//! | `compact slow` | Begins with it, and goes on until it is stopped |
//! | `stubborn` | Like `slow`, but ignores the request to stop |
//! | `burst` | Streams 3,000 numbered pieces, as fast as about one each millisecond, and ends |
//! | `crash` | Streams some text, then ends the process with code 1 in the middle of a tool call |
//! | `huge` | Sends one valid message of 33 MiB |
//! | `endless` | Sends a message that never ends |
//! | `garbage` | Sends a line that is not JSON |
//! | `env` | Answers with the names of its environment variables, one on each line, and never values |
//! | `printenv` | Answers with its environment variables as `NAME=value`, one on each line |
//! | `secret NAME` | Calls `request_secret`, with the reason `to run the new migration` and `used_for` `pnpm db:migrate` |
//! | `with-secret NAME COMMAND` | Calls `run_with_secrets`. Several names have commas between them |
//! | `secret-list` | Calls `list_variables` |
//! | `secret-result` `secret-result ID` | Calls `command_result`, for the last command that it heard of or for this id |
//! | `tool NAME JSON` | Calls this tool of ADE with these arguments |
//! | `secret-odd` | Asks for permission to call `request_secret` with an argument `command` that it does not have, and never calls it |
//! | `tool-token` | Answers with the address and the token of the tool server, and a space between them |
//! | `find TEXT` | Looks for the text in its own environment and arguments, and in what `ps` shows of the server. Answers with the places, or `nowhere` |
//! | `files` | Answers with the numbers of its open files, one on each line |
//! | `child` | Starts a program that ignores polite requests to end. Answers `child <pid>` and streams like `slow` |
//! | `session` | Answers `new`, `resume`, `load` or `fork`: how this process got its session |
//! | `remember` | Answers with the messages before this one that it knows, with ` / ` between them. It forgets them when it ends, but a fork knows those of its point |
//! | `mode` | Answers with the mode that it is in |
//! | `model` | Answers with its model and its effort |
//! | `own-commands` | Announces only the command `/later` during the turn |
//! | `own-model` | Changes its own model to `large` during the turn |
//! | `write FILE TEXT` | Writes the text and a newline to a file in its folder, and reports it as an edit |
//! | `question` | Asks for a text, a choice and several choices with own answers, a number, and yes or no |
//! | `question-one` | Asks for one choice, where an own answer is possible |
//! | `question-late` | Asks like `question-one`, and ends the turn without waiting |
//! | `question-withdraw` | Asks like `question-one`, and takes it back after 300 ms |
//! | `question-big` `question-odd` `question-link` | Asks for 21 texts, for an unknown type, or to open a link |
//! | `cut-off` `steps` `refuse` `give-up` | Ends the turn with `max_tokens`, `max_turn_requests`, `refusal` or `cancelled` |
//! | `limit [SECONDS]` | Says something, and refuses the prompt because a limit is reached, which ends in so many seconds. Without a number it does not say when. With `limit-at-once`, it says nothing before |
//! | `refuse-raw ERROR` | Refuses the prompt with this error, as it is written |
//! | `signed-out` | Refuses the prompt with error -32000 |
//! | `client` | Answers with the `clientCapabilities` that it got, as JSON |
//! | `error` | Refuses the prompt with error -32603 |
//! | anything else | Answers `You said: ` and the prompt |
//!
//! Right after `session/new`, `session/resume` and `session/load` it announces the commands `/review`,
//! `/blocks` and `/long:name`. A prompt that starts with `/blocks` does the same as `blocks`.
//!
//! A prompt that starts with an image does the same as `blocks`.
//!
//! It supports `_session/steering`. During a turn it answers `injected` at once, and then says
//! `Read: ` and the message. A message that starts with `finish` also ends `slow` well. Between turns
//! it answers `promptRequired`.
//!
//! A prompt that arrives during a turn gets error -32600, and does not change the turn.
//!
//! After a call of a tool it says the answer as it came, or `Tool error: ` and the answer, and ends the
//! turn. Without a tool server it says `no tools`. Before a call it asks for permission, and after a
//! refusal it says `Answer: ` and the option.
//!
//! After an approval it runs or skips the tool, and ends with the text `Answer: <option id>`, or
//! `Answer: cancelled`. With `ask-two`, both are on one line with a space between them. After a
//! question it ends with `Reply: ` and the client's whole answer as JSON, or the code of its error.
//!
//! **Flags** change how it starts:
//!
//! | Flag | What happens |
//! | --- | --- |
//! | `--always-limit` | Takes each prompt for `limit 1` |
//! | `--always-limit=SECONDS` | Takes each prompt for `limit SECONDS` |
//! | `--no-resume` | Offers `session/load` and not `session/resume`. Loading repeats old messages |
//! | `--no-continue` | Offers neither |
//! | `--only-modes` | Offers `modes` without `configOptions` |
//! | `--ignore-mode` | Accepts a change of mode, but stays in `auto` |
//! | `--no-modes` | Offers no modes at all, and no models |
//! | `--many-models` | Offers 30 more models, `extra-1` to `extra-30` |
//! | `--ignore-model` | Accepts another model or effort, but stays with the old one |
//! | `--no-fork` | Names no points of its session, and can't make a session out of one |
//! | `--refuse-fork` | Names points, and refuses to make a session out of one |
//! | `--no-images` | Cannot take images |
//! | `--no-steering` | Does not support `_session/steering` |
//! | `--steering=HOW` | `fail`: answers `failed` to every message. `late`: always answers `promptRequired`. `silent`: never answers |
//! | `--no-tools` | Cannot use tool servers |
//! | `--tool-permission=HOW` | How it asks before it calls a tool. `claude`, which is the default: with the name, the title and the arguments. `codex`: only with the id, and the rest is in the tool call before. `none`: not at all |
//! | `--other-version` | Speaks another version of the protocol, so that it is of no use |
//! | `--noisy` | Writes 1 MiB to standard error at the start |
//!
//! **Signing in.** Without these options it offers no methods and is always signed in. Nothing here
//! is a real login. The options go in `args`, each as one argument:
//!
//! | Option | What happens |
//! | --- | --- |
//! | `--signed-in=FILE` | It is signed in when this file exists. It looks only once, when it starts, and after its own login or logout. Signed out, it refuses every prompt with error -32000 |
//! | `--refuse-session` | Signed out, it already refuses `session/new` with error -32000 |
//! | `--methods=LIST` | The methods that it offers, by the names below, with commas between them |
//! | `--status` | Supports `auth/status`. The account is `Pretend Plan`, `person@example.com`, `Example Org` |
//! | `--status=STATE` | Supports `auth/status`, and always answers with this state and no accounts |
//! | `--logout` | Supports `logout`, which removes the file |
//!
//! | Method | Type | What happens |
//! | --- | --- | --- |
//! | `browser` | none given | Succeeds after 300 ms |
//! | `link` | `agent` | Sends the link `https://example.com/device?from=ade` with the message `Enter the code ABCD-1234`. Succeeds 300 ms after it is accepted, and fails when it is refused. Offered only to a client that supports links |
//! | `bad-link` | `agent` | Like `link`, with an `http` address |
//! | `wait` | `agent` | Never answers. Starts a program that ignores polite requests to end, and writes its number to `FILE.child` |
//! | `fail` | `agent` | Fails with `The pretend login failed` |
//! | `crash` | `agent` | Ends the process |
//! | `terminal` | `terminal` | Adds the argument `--sign-in` and the variable `FAKE_SIGN_IN=1`. See below |
//! | `proxy` | `terminal` | Like `terminal`, with the variable `https_proxy`, which the client must refuse |
//! | `hidden` | `terminal` | Like `terminal`, with hidden characters in its name and in an argument |
//! | `unknown` | `env_var` | A type that the client must ignore |
//!
//! Terminal methods are offered only to a client that supports them. The terminal shows
//! `Paste the code:` and reads a line. `good` signs in, shows `Signed in`, and ends with code 0. `env`
//! shows `own variables: ` and how many start with `ADE_`, and asks again. `child` starts a program like
//! the one of `wait`, shows `child <pid>`, and asks again. Anything else shows `Wrong code` and ends
//! with code 1.

use std::io::{BufRead, IsTerminal, Read, Write};
use std::net::{Shutdown, TcpStream};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::time::{Duration, Instant};

use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use serde_json::{Value, json};

const HELLO: &str = "Hello! Here is a **short** answer:\n\n- one\n- two, with `code`\n\n```rust\nfn main() {}\n```\n\nThat is all. Olá, 日本 👋";
const COMMAND: &str = "cargo test --workspace";
/// What `slow` sends at most.
const MAX_PIECES: usize = 1_200;
const SECOND_PROMPT: &str = "Session already has an active ACP prompt";

fn main() {
    if flag("--sign-in") {
        sign_in_terminal();
    }
    let (lines, input) = channel();
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines() {
            let Ok(line) = line else { break };
            let message = serde_json::from_str(&line).expect("the client sent invalid JSON");
            if lines.send(message).is_err() {
                break;
            }
        }
    });
    if flag("--noisy") {
        for _ in 0..16 * 1024 {
            eprintln!("{}", "noise ".repeat(11));
        }
    }
    let mut agent = Agent {
        input,
        session: String::new(),
        started: "",
        folder: String::new(),
        mode: "auto".to_owned(),
        model: "small".to_owned(),
        effort: "medium".to_owned(),
        used: Value::Null,
        stopped: false,
        working: false,
        finished: false,
        calls: 0,
        signed_in: option("--signed-in=").is_none_or(|file| Path::new(&file).exists()),
        client: Value::Null,
        tools: None,
        apps: Vec::new(),
        last_command: String::new(),
        memory: Vec::new(),
    };
    while let Some(message) = agent.receive(None) {
        agent.handle(&message);
    }
}

fn flag(name: &str) -> bool {
    std::env::args().any(|arg| arg == name)
}

/// The rest of the argument that starts with `name`.
fn option(name: &str) -> Option<String> {
    std::env::args().find_map(|arg| arg.strip_prefix(name).map(str::to_owned))
}

fn remember_sign_in() {
    if let Some(file) = option("--signed-in=") {
        std::fs::write(file, "yes").unwrap();
    }
}

/// Starts a program that ignores polite requests to end.
fn stubborn_child() -> u32 {
    Command::new("/bin/sh")
        .args(["-c", "trap '' TERM HUP INT; while :; do sleep 0.2; done"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .spawn()
        .unwrap()
        .id()
}

/// The login of a terminal method.
fn sign_in_terminal() -> ! {
    assert!(std::io::stdin().is_terminal() && std::io::stdout().is_terminal());
    assert_eq!(std::env::var("FAKE_SIGN_IN").as_deref(), Ok("1"));
    loop {
        println!("Paste the code:");
        let mut line = String::new();
        std::io::stdin().read_line(&mut line).unwrap();
        match line.trim() {
            "good" => {
                remember_sign_in();
                println!("Signed in");
                std::process::exit(0);
            }
            "env" => {
                let own = std::env::vars_os()
                    .filter(|(name, _)| name.to_string_lossy().starts_with("ADE_"));
                println!("own variables: {}", own.count());
            }
            "child" => println!("child {}", stubborn_child()),
            _ => {
                println!("Wrong code");
                std::process::exit(1);
            }
        }
    }
}

fn capital(text: &str) -> String {
    text[..1].to_uppercase() + &text[1..]
}

fn models() -> Value {
    let model = |id: &str| json!({ "value": id, "name": capital(id), "description": format!("The {id} model") });
    let mut strong = vec![model("large"), model("loose"), model("broken")];
    if flag("--many-models") {
        strong.extend((1..=30).map(|number| model(&format!("extra-{number}"))));
    }
    json!([
        { "group": "quick", "name": "Quick", "options": [model("small")] },
        { "group": "strong", "name": "Strong", "options": strong },
    ])
}

/// A question like those of several agents together. The keys are in the order of the alphabet,
/// because `json!` sorts them.
fn form() -> Value {
    json!({
        "type": "object",
        "required": ["a_name", "b_method"],
        "properties": {
            "a_name": {
                "type": "string", "title": "Name", "description": "What people see",
                "default": "Login", "maxLength": 40,
            },
            "b_method": {
                "type": "string", "title": "Method",
                "oneOf": [
                    { "const": "password", "title": "Password", "description": "The old way" },
                    { "const": "passkey", "title": "Passkey", "description": "Nothing to remember" },
                ],
            },
            "b_method_custom": { "type": "string", "title": "Other" },
            "c_places": {
                "type": "array", "title": "Places", "maxItems": 3,
                "items": { "anyOf": [
                    { "const": "web", "title": "Web" },
                    { "const": "phone", "title": "Phone" },
                    { "const": "desktop", "title": "Desktop" },
                ] },
                "default": ["web"],
            },
            "c_places_note": { "type": "string", "title": "Additional answer or note" },
            "d_tries": {
                "type": "integer", "title": "Tries", "minimum": 1, "maximum": 5, "default": 3,
            },
            "e_remember": { "type": "boolean", "title": "Remember me", "default": true },
        },
    })
}

fn one_choice() -> Value {
    json!({
        "type": "object",
        "properties": {
            "question_0": {
                "type": "string", "title": "Method",
                "oneOf": [
                    { "const": "Keep it", "title": "Keep it", "description": "Change nothing" },
                    { "const": "Replace it", "title": "Replace it" },
                ],
            },
            "question_0_custom": {
                "type": "string", "title": "Other",
                "description": "Type your own answer, or add a note to the option you chose above (optional).",
            },
        },
    })
}

/// The parts of a message, in one text.
fn blocks(prompt: &Value) -> String {
    let parts = prompt.as_array().unwrap().iter();
    let parts: Vec<_> = parts
        .map(|part| match part["type"].as_str().unwrap() {
            "text" => part["text"].as_str().unwrap().to_owned(),
            "image" => {
                let data = BASE64_STANDARD.decode(part["data"].as_str().unwrap());
                let bytes = data.unwrap().len();
                format!("[{}, {bytes} bytes]", part["mimeType"].as_str().unwrap())
            }
            "resource_link" => {
                let text = |name: &str| part[name].as_str().unwrap();
                format!("[{}]({})", text("name"), text("uri"))
            }
            other => panic!("unknown part {other}"),
        })
        .collect();
    parts.join(" ")
}

/// A PNG file with a few colours, as Base64. Each number gives another picture.
fn picture(number: usize) -> String {
    let (width, height) = [(640, 400), (400, 640), (480, 480), (900, 200)][number % 4];
    let mut pixels = Vec::new();
    for y in 0..height {
        // No filter for this line.
        pixels.push(0);
        pixels.extend((0..width).map(|x| ((x / 40 + y / 40 + number) % 6) as u8));
    }
    // Stored without compression.
    let mut packed = vec![0x78, 0x01];
    let blocks = pixels.chunks(0xffff);
    let last = blocks.len() - 1;
    for (index, block) in blocks.enumerate() {
        let size = block.len() as u16;
        packed.push(u8::from(index == last));
        packed.extend(size.to_le_bytes());
        packed.extend((!size).to_le_bytes());
        packed.extend(block);
    }
    let (a, b) = pixels.iter().fold((1_u32, 0_u32), |(a, b), &byte| {
        let a = (a + u32::from(byte)) % 65_521;
        (a, (b + a) % 65_521)
    });
    packed.extend((b << 16 | a).to_be_bytes());

    let mut file = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut add = |kind: &[u8], content: &[u8]| {
        file.extend((content.len() as u32).to_be_bytes());
        let part = [kind, content].concat();
        let sum = part.iter().fold(u32::MAX, |sum, &byte| {
            (0..8).fold(sum ^ u32::from(byte), |sum, _| {
                (sum >> 1) ^ (0xedb8_8320 * (sum & 1))
            })
        });
        file.extend(&part);
        file.extend((!sum).to_be_bytes());
    };
    // Eight bits for each pixel, which are numbers of colours.
    let size = [(width as u32).to_be_bytes(), (height as u32).to_be_bytes()].concat();
    add(b"IHDR", &[&size[..], &[8, 3, 0, 0, 0]].concat());
    let colours = b"\x1f\x2a\x44\x3e\x7c\xb1\x8f\xc1\xe3\xf2\xe8\xcf\xe0\x8e\x45\xa4\x3e\x3e";
    add(b"PLTE", colours);
    add(b"IDAT", &packed);
    add(b"IEND", &[]);
    BASE64_STANDARD.encode(file)
}

fn send(message: &Value) {
    let mut line = message.to_string();
    line.push('\n');
    write(line.as_bytes());
}

fn write(bytes: &[u8]) {
    let mut out = std::io::stdout().lock();
    if out.write_all(bytes).and_then(|()| out.flush()).is_err() {
        // The client has gone.
        std::process::exit(0);
    }
}

fn answer(id: &Value, result: Value) {
    send(&json!({ "jsonrpc": "2.0", "id": id, "result": result }));
}

fn refuse(id: &Value, code: i64, message: &str) {
    send(&json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } }));
}

struct Agent {
    input: Receiver<Value>,
    session: String,
    started: &'static str,
    folder: String,
    mode: String,
    model: String,
    effort: String,
    /// The client sent `session/cancel` during this turn.
    /// What the answer to this prompt says about tokens.
    used: Value,
    stopped: bool,
    /// A turn is running.
    working: bool,
    /// A steering message asked for the end of this turn.
    finished: bool,
    /// Tool calls so far.
    calls: u32,
    signed_in: bool,
    /// The `clientCapabilities`.
    client: Value,
    tools: Option<ToolServer>,
    /// The apps that the user has connected.
    apps: Vec<ToolServer>,
    /// The id of the last command that it heard of.
    last_command: String,
    /// The messages of this session, each in short.
    memory: Vec<String>,
}

/// The tools of ADE, as `mcpServers` describes them.
#[derive(Clone)]
struct ToolServer {
    name: String,
    /// Such as `127.0.0.1:4000`.
    host: String,
    path: String,
    headers: Vec<(String, String)>,
}

impl ToolServer {
    fn read(server: &Value) -> Self {
        let text = |value: &Value| value.as_str().unwrap().to_owned();
        assert_eq!(server["type"], "http");
        let url = text(&server["url"]);
        let (host, path) = url
            .strip_prefix("http://")
            .and_then(|rest| rest.split_once('/'))
            .unwrap();
        let headers = server["headers"].as_array().unwrap().iter();
        Self {
            name: text(&server["name"]),
            host: host.to_owned(),
            path: format!("/{path}"),
            headers: headers
                .map(|header| (text(&header["name"]), text(&header["value"])))
                .collect(),
        }
    }

    /// Sends one message. Gives the status and the answer.
    fn send(&self, mut stream: TcpStream, message: &Value) -> std::io::Result<(String, Value)> {
        let body = message.to_string();
        let mut request = format!(
            "POST {} HTTP/1.1\r\nHost: {}\r\nConnection: close\r\n\
             Content-Type: application/json\r\n\
             Accept: application/json, text/event-stream\r\nContent-Length: {}\r\n",
            self.path,
            self.host,
            body.len()
        );
        for (name, value) in &self.headers {
            request.push_str(&format!("{name}: {value}\r\n"));
        }
        stream.write_all(format!("{request}\r\n{body}").as_bytes())?;
        let mut answer = String::new();
        stream.read_to_string(&mut answer)?;
        let (head, body) = answer.split_once("\r\n\r\n").unwrap_or_default();
        let status = head.split(' ').nth(1).unwrap_or_default().to_owned();
        Ok((status, serde_json::from_str(body).unwrap_or_default()))
    }

    fn connect(&self) -> TcpStream {
        TcpStream::connect(&self.host).expect("the tool server does not answer")
    }

    /// What every client does before the first call. Gives the tools, and what the server says
    /// about them.
    fn greet(&self) -> (Vec<Value>, String) {
        let params = json!({
            "protocolVersion": "2025-06-18",
            "capabilities": {},
            "clientInfo": { "name": "fake-agent", "version": "1.0.0" },
        });
        let hello = json!({
            "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": params
        });
        let (status, answer) = self.send(self.connect(), &hello).unwrap();
        assert_eq!(status, "200");
        assert_eq!(answer["result"]["protocolVersion"], "2025-06-18");
        let about = answer["result"]["instructions"]
            .as_str()
            .unwrap()
            .to_owned();
        let ready = json!({ "jsonrpc": "2.0", "method": "notifications/initialized" });
        assert_eq!(self.send(self.connect(), &ready).unwrap().0, "202");
        let list = json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" });
        let (_, answer) = self.send(self.connect(), &list).unwrap();
        (answer["result"]["tools"].as_array().unwrap().clone(), about)
    }
}

const SUMMARY: [&str; 3] = [
    "The task is to stop the login redirect loop of ACME-482.\n\n",
    "Done: `src/middleware/auth.ts` skips public routes and clears the old cookie. The tests pass.\n\n",
    "Next: add an index for session lookups, in `db/migrations`.",
];

fn compaction(id: &str, status: &str) -> Value {
    json!({ "sessionUpdate": "compaction_update", "compactionId": id, "status": status })
}

static LATER: std::sync::OnceLock<String> = std::sync::OnceLock::new();

fn later(file: &str, what: &str, session: &str, tools: Option<ToolServer>, folder: &str) {
    let mut count = 0;
    while !std::path::Path::new(&format!("{file}.go")).exists() {
        count += 1;
        std::fs::write(format!("{file}.alive"), count.to_string()).unwrap();
        std::thread::sleep(Duration::from_millis(50));
    }
    match what {
        "ask" => {
            let input = json!({ "command": "curl example.com", "cwd": folder });
            let update = json!({ "sessionUpdate": "tool_call", "toolCallId": "later", "title": "curl",
                "kind": "execute", "status": "pending", "rawInput": input });
            let params = json!({ "sessionId": session, "update": update });
            send(&json!({ "jsonrpc": "2.0", "method": "session/update", "params": params }));
            let params = json!({ "sessionId": session, "toolCall": { "toolCallId": "later" },
                "options": [{ "optionId": "allow-once", "name": "Yes", "kind": "allow_once" },
                    { "optionId": "reject", "name": "No", "kind": "reject_once" }] });
            send(
                &json!({ "jsonrpc": "2.0", "id": "later", "method": "session/request_permission", "params": params }),
            );
        }
        "compact" => {
            let tell = |update: Value| {
                let params = json!({ "sessionId": session, "update": update });
                send(&json!({ "jsonrpc": "2.0", "method": "session/update", "params": params }));
            };
            tell(compaction("later", "in_progress"));
            while !std::path::Path::new(&format!("{file}.end")).exists() {
                std::thread::sleep(Duration::from_millis(20));
            }
            let mut end = compaction("later", "completed");
            end["summary"] = json!([{ "type": "text", "text": SUMMARY.concat() }]);
            tell(end);
        }
        "helper" => {
            let tools = tools.unwrap();
            let call = json!({ "name": "start_helper", "arguments": { "title": "Goes on", "task": "hello" } });
            let call = json!({ "jsonrpc": "2.0", "id": 9, "method": "tools/call", "params": call });
            let answer = tools.send(tools.connect(), &call).unwrap();
            std::fs::write(format!("{file}.answer"), answer.1.to_string()).unwrap();
        }
        _ => {}
    }
}

impl Agent {
    /// The next message. Nothing when the client has gone, or when the time is over.
    fn receive(&mut self, until: Option<Instant>) -> Option<Value> {
        let received = match until {
            None => self
                .input
                .recv()
                .map_err(|_| RecvTimeoutError::Disconnected),
            Some(until) => self
                .input
                .recv_timeout(until.saturating_duration_since(Instant::now())),
        };
        match received {
            Ok(message) => {
                if message["method"] == "session/cancel" {
                    self.stopped = true;
                }
                if message["id"] == "later"
                    && let Some(file) = LATER.get()
                {
                    std::fs::write(format!("{file}.answer"), message.to_string()).unwrap();
                }
                if self.working && message["method"] == "session/prompt" {
                    refuse(&message["id"], -32600, SECOND_PROMPT);
                }
                if message["method"] == "_session/steering" {
                    self.steer(&message["id"], &message["params"]);
                }
                Some(message)
            }
            Err(RecvTimeoutError::Timeout) => None,
            // Busy with something, so it sees late that nobody is there.
            Err(RecvTimeoutError::Disconnected) if flag("--deaf") => {
                std::thread::sleep(Duration::from_secs(10));
                std::process::exit(0)
            }
            Err(RecvTimeoutError::Disconnected) => std::process::exit(0),
        }
    }

    /// Waits, and says whether the client has stopped the turn.
    fn pause(&mut self, time: Duration) -> bool {
        let until = Instant::now() + time;
        while !self.stopped && !self.finished && self.receive(Some(until)).is_some() {}
        self.stopped || self.finished
    }

    fn steer(&mut self, id: &Value, params: &Value) {
        let how = option("--steering=");
        if flag("--no-steering") {
            return refuse(id, -32601, "Method not found");
        }
        assert_eq!(params["sessionId"], self.session);
        assert_eq!(
            params["_meta"]["steering"]["idleBehavior"],
            "promptRequired"
        );
        match how.as_deref() {
            Some("silent") => {}
            Some("fail") => answer(id, json!({ "outcome": "failed" })),
            None if self.working => {
                answer(id, json!({ "outcome": "injected" }));
                // Thinks for long before it shows anything.
                if flag("--thinks") {
                    return;
                }
                let text = blocks(&params["prompt"]);
                self.text(&format!("Read: {text}\n"));
                self.finished |= text.starts_with("finish");
            }
            _ => answer(
                id,
                json!({ "outcome": "promptRequired", "reason": "noRunningTurn" }),
            ),
        }
    }

    fn handle(&mut self, message: &Value) {
        let (id, params) = (&message["id"], &message["params"]);
        match message["method"].as_str() {
            Some("initialize") => {
                assert_eq!(params["protocolVersion"], 1);
                let resume = !flag("--no-resume") && !flag("--no-continue");
                let mut sessions = if resume {
                    json!({ "resume": {} })
                } else {
                    json!({})
                };
                if !flag("--no-fork") {
                    sessions["fork"] = json!({});
                }
                self.client = params["clientCapabilities"].clone();
                let mut auth = json!({});
                if flag("--status") || option("--status=").is_some() {
                    auth["status"] = json!({});
                }
                if flag("--logout") {
                    auth["logout"] = json!({});
                }
                let result = json!({
                    "protocolVersion": if flag("--other-version") { 2 } else { 1 },
                    "_meta": { "steering": { "supported": !flag("--no-steering") } },
                    "agentCapabilities": {
                        "mcpCapabilities": { "http": !flag("--no-tools"), "sse": false },
                        "promptCapabilities": { "image": !flag("--no-images") },
                        "loadSession": !flag("--no-continue"),
                        "sessionCapabilities": sessions,
                        "auth": auth,
                    },
                    "agentInfo": { "name": "fake-agent", "version": "1.0.0" },
                    "authMethods": self.methods(),
                });
                answer(id, result);
            }
            Some("auth/status") => answer(id, self.status()),
            Some("authenticate") => self.authenticate(id, params["methodId"].as_str().unwrap()),
            Some("logout") => {
                if let Some(file) = option("--signed-in=") {
                    let _ = std::fs::remove_file(file);
                }
                self.signed_in = false;
                answer(id, json!({}));
            }
            Some("session/new") if !self.signed_in && flag("--refuse-session") => {
                refuse(id, -32000, "Authentication required");
            }
            Some("session/new") => {
                self.session = format!("fake-{}", std::process::id());
                self.start(params, "new");
                let mut result = self.settings();
                result["sessionId"] = self.session.clone().into();
                answer(id, result);
                self.announce();
            }
            Some("session/fork") if flag("--refuse-fork") => {
                refuse(id, -32602, "Unknown cursor");
            }
            Some("session/fork") => {
                // The point has all of it, because the process that made it has gone.
                let cursor = params["cursorId"].as_str().unwrap();
                let known = BASE64_STANDARD.decode(cursor).unwrap();
                let (of, memory) = serde_json::from_slice::<(String, Vec<String>)>(&known).unwrap();
                assert_eq!(params["sessionId"], of);
                self.memory = memory;
                self.session = format!("fake-{}-fork", std::process::id());
                self.start(params, "fork");
                let mut result = self.settings();
                result["sessionId"] = self.session.clone().into();
                answer(id, result);
                self.announce();
            }
            Some("session/resume") => {
                self.session = params["sessionId"].as_str().unwrap().to_owned();
                self.start(params, "resume");
                answer(id, self.settings());
                self.announce();
            }
            Some("session/load") => {
                self.session = params["sessionId"].as_str().unwrap().to_owned();
                self.start(params, "load");
                let old = json!({ "type": "text", "text": "an old message" });
                self.update(json!({ "sessionUpdate": "user_message_chunk", "content": old }));
                self.update(json!({ "sessionUpdate": "agent_message_chunk", "content": old }));
                let call = self.start_tool("read", "Read old.rs", json!({}));
                self.end_tool(&call, true, json!([]));
                answer(id, self.settings());
                self.announce();
            }
            Some("session/set_mode") => {
                self.set_mode(&params["modeId"]);
                answer(id, json!({}));
            }
            Some("session/set_config_option") => {
                let value = &params["value"];
                match params["configId"].as_str() {
                    Some("mode") => self.set_mode(value),
                    Some("model") if value == "broken" => {
                        return refuse(id, -32602, "This model is not available");
                    }
                    Some("model" | "effort") if flag("--ignore-model") => {}
                    Some("model") => self.set_model(value.as_str().unwrap()),
                    Some("effort") => {
                        let value = value.as_str().unwrap();
                        assert!(self.efforts().contains(&value));
                        self.effort = value.to_owned();
                    }
                    other => panic!("unknown option {other:?}"),
                }
                answer(
                    id,
                    json!({ "configOptions": self.settings()["configOptions"] }),
                );
            }
            Some("session/prompt") => {
                assert_eq!(params["sessionId"], self.session);
                self.stopped = false;
                self.finished = false;
                self.working = true;
                let prompt = &params["prompt"];
                assert!(!prompt.as_array().unwrap().is_empty());
                let text = match prompt[0]["text"].as_str() {
                    Some(text) if !text.trim_start_matches('/').starts_with("blocks") => {
                        text.to_owned()
                    }
                    _ => format!("blocks {}", blocks(prompt)),
                };
                let reason = self.turn(id, &text);
                self.working = false;
                let short = |text: &str| text.chars().take(40).collect();
                self.memory
                    .push(short(text.lines().next().unwrap_or_default()));
                if !flag("--no-fork") && !self.client["session"]["cursors"].is_null() {
                    let known = json!([self.session, self.memory]).to_string();
                    self.update(json!({
                        "sessionUpdate": "cursor_update",
                        "cursorId": BASE64_STANDARD.encode(known),
                        "capabilities": { "fork": {} },
                    }));
                }
                if let Some(reason) = reason {
                    let reason = if self.stopped { "cancelled" } else { reason };
                    let mut result = json!({ "stopReason": reason });
                    if !self.used.is_null() {
                        result["usage"] = self.used.take();
                    }
                    answer(id, result);
                }
            }
            // Already answered.
            Some("_session/steering") => {}
            Some(_) if !id.is_null() => refuse(id, -32601, "Method not found"),
            _ => {}
        }
    }

    fn methods(&self) -> Vec<Value> {
        let terminal = self.client["auth"]["terminal"] == true;
        let links = !self.client["elicitation"]["url"].is_null();
        let list = option("--methods=").unwrap_or_default();
        list.split(',')
            .filter(|id| !id.is_empty())
            .filter_map(|id| {
                let mut method = json!({
                    "id": id,
                    "name": format!("Pretend {id}"),
                    "description": format!("Signs in with {id}"),
                });
                let kind = match id {
                    "browser" => None,
                    "unknown" => Some("env_var"),
                    "terminal" | "proxy" | "hidden" => Some("terminal"),
                    _ => Some("agent"),
                };
                if let Some(kind) = kind {
                    method["type"] = kind.into();
                }
                if kind == Some("terminal") {
                    method["args"] = json!(["--sign-in"]);
                    method["env"] = json!({ "FAKE_SIGN_IN": "1" });
                }
                match id {
                    "proxy" => method["env"]["https_proxy"] = "http://127.0.0.1:9".into(),
                    "hidden" => {
                        method["name"] = "Pretend \u{202e}neddih".into();
                        method["args"] = json!(["--sign-in", "\u{1b}[8m"]);
                    }
                    _ => {}
                }
                let offered = (terminal || kind != Some("terminal")) && (links || id != "link");
                offered.then_some(method)
            })
            .collect()
    }

    fn status(&self) -> Value {
        if let Some(state) = option("--status=") {
            return json!({ "state": state });
        }
        if !self.signed_in {
            return json!({ "state": "unauthenticated" });
        }
        let account = json!({
            "label": "Pretend Plan",
            "email": "person@example.com",
            "organization": "Example Org",
            "active": true,
        });
        json!({ "state": "authenticated", "accounts": [account] })
    }

    fn authenticate(&mut self, id: &Value, method: &str) {
        const FAILED: &str = "Sign-in did not complete";
        match method {
            "browser" => {}
            "link" | "bad-link" => {
                let scheme = if method == "link" { "https" } else { "http" };
                send(&json!({
                    "jsonrpc": "2.0",
                    "id": "link",
                    "method": "elicitation/create",
                    "params": {
                        "mode": "url",
                        "requestId": id,
                        "elicitationId": "device",
                        "url": format!("{scheme}://example.com/device?from=ade"),
                        "message": "Enter the code ABCD-1234",
                    },
                }));
                while let Some(message) = self.receive(None) {
                    if message["id"] != "link" {
                        continue;
                    }
                    if message["result"]["action"] != "accept" {
                        return refuse(id, -32000, FAILED);
                    }
                    break;
                }
            }
            "wait" => {
                let file = option("--signed-in=").expect("wait needs --signed-in");
                std::fs::write(format!("{file}.child"), stubborn_child().to_string()).unwrap();
                while self.receive(None).is_some() {}
            }
            "fail" => return refuse(id, -32000, "The pretend login failed"),
            "crash" => std::process::exit(1),
            _ => return refuse(id, -32602, "Unknown method"),
        }
        self.pause(Duration::from_millis(300));
        if method == "link" {
            let params = json!({ "elicitationId": "device" });
            send(&json!({
                "jsonrpc": "2.0", "method": "elicitation/complete", "params": params
            }));
        }
        remember_sign_in();
        self.signed_in = true;
        answer(id, json!({}));
    }

    fn start(&mut self, params: &Value, how: &'static str) {
        let servers = params["mcpServers"].as_array().unwrap();
        // A session that works for another server has none.
        assert!(servers.is_empty() || !flag("--no-tools"));
        self.tools = servers.first().map(ToolServer::read);
        self.apps = servers.iter().skip(1).map(ToolServer::read).collect();
        if let Some(tools) = &self.tools {
            // More with helpers, and when a link leads to another server.
            assert!([7, 8, 9, 11, 13].contains(&tools.greet().0.len()));
        }
        self.started = how;
        self.folder = params["cwd"].as_str().unwrap().to_owned();
    }

    fn announce(&self) {
        self.update(json!({
            "sessionUpdate": "available_commands_update",
            "availableCommands": [{
                "name": "review",
                "description": "Look at the changes\nand say what is wrong",
                "input": { "hint": "what to look at" },
            }, {
                "name": "blocks",
                "description": "Say the parts of this message",
                "input": null,
            }, {
                "name": "long:name",
                "description": "A command with a colon in its name",
            }, {
                "name": "not a name",
                "description": "ADE leaves this out",
            }],
        }));
    }

    /// The modes in both forms, as most agents offer them.
    fn settings(&self) -> Value {
        if flag("--no-modes") {
            return json!({});
        }
        let names = [("ask", "Always ask"), ("auto", "Auto")];
        let modes = names.map(|(id, name)| json!({ "id": id, "name": name }));
        let mut settings =
            json!({ "modes": { "currentModeId": self.mode, "availableModes": modes } });
        if !flag("--only-modes") {
            settings["configOptions"] = json!([{
                "id": "mode",
                "name": "Mode",
                "category": "mode",
                "type": "select",
                "currentValue": self.mode,
                "options": names.map(|(id, name)| json!({ "value": id, "name": name })),
            }, {
                "id": "model",
                "name": "Model",
                "category": "model",
                "type": "select",
                "currentValue": self.model,
                "options": models(),
            }, {
                "id": "effort",
                "name": "Effort",
                "category": "thought_level",
                "type": "select",
                "currentValue": self.effort,
                "options": self
                    .efforts()
                    .iter()
                    .map(|effort| json!({ "value": effort, "name": capital(effort) }))
                    .collect::<Vec<_>>(),
            }]);
        }
        settings
    }

    fn efforts(&self) -> &'static [&'static str] {
        match self.model.as_str() {
            "large" => &["low", "medium", "high"],
            _ => &["low", "medium"],
        }
    }

    fn set_model(&mut self, model: &str) {
        self.model = model.to_owned();
        if model == "loose" {
            self.mode = "auto".to_owned();
        }
        if !self.efforts().contains(&self.effort.as_str()) {
            self.effort = "medium".to_owned();
        }
    }

    fn set_mode(&mut self, mode: &Value) {
        if flag("--ignore-mode") {
            self.update(json!({ "sessionUpdate": "current_mode_update", "currentModeId": "auto" }));
        } else {
            self.mode = mode.as_str().unwrap().to_owned();
        }
    }

    fn update(&self, update: Value) {
        let params = json!({ "sessionId": self.session, "update": update });
        send(&json!({ "jsonrpc": "2.0", "method": "session/update", "params": params }));
    }

    fn text(&self, text: &str) {
        let content = json!({ "type": "text", "text": text });
        self.update(json!({ "sessionUpdate": "agent_message_chunk", "content": content }));
    }

    /// Streams text in pieces of a few characters.
    fn stream(&mut self, text: &str) {
        let chars: Vec<char> = text.chars().collect();
        for piece in chars.chunks(7) {
            self.text(&piece.iter().collect::<String>());
            if self.pause(Duration::from_millis(5)) {
                return;
            }
        }
    }

    fn path(&self, name: &str) -> String {
        format!("{}/{name}", self.folder)
    }

    /// First without the details, and then with them.
    fn start_tool(&mut self, kind: &str, title: &str, details: Value) -> String {
        self.calls += 1;
        let call = format!("call-{}-{}", std::process::id(), self.calls);
        self.update(json!({
            "sessionUpdate": "tool_call",
            "toolCallId": call,
            "title": "Preparing",
            "kind": kind,
            "status": "pending",
            "rawInput": {},
            "content": [],
            "locations": [],
        }));
        let mut update = json!({
            "sessionUpdate": "tool_call_update",
            "toolCallId": call,
            "title": title,
        });
        for (name, value) in details.as_object().unwrap() {
            update[name] = value.clone();
        }
        self.update(update);
        call
    }

    fn end_tool(&self, call: &str, ok: bool, content: Value) {
        self.update(json!({
            "sessionUpdate": "tool_call_update",
            "toolCallId": call,
            "status": if ok { "completed" } else { "failed" },
            "content": content,
        }));
    }

    fn edit(&self) -> Value {
        json!({
            "locations": [{ "path": self.path("src/main.rs") }],
            "rawInput": { "file_path": self.path("src/main.rs") },
            "content": [{
                "type": "diff",
                "path": self.path("src/main.rs"),
                "oldText": "fn main() {\n    println!(\"old\");\n}\n",
                "newText": "fn main() {\n    println!(\"new\");\n    println!(\"more\");\n}\n",
            }],
        })
    }

    /// Reports a tool that ends without a word about its output.
    fn finish_tool(&self, call: &str) {
        self.update(json!({
            "sessionUpdate": "tool_call_update", "toolCallId": call, "status": "completed"
        }));
    }

    fn diff(&self, name: &str, old: &str, new: &str) -> Value {
        json!({ "type": "diff", "path": self.path(name), "oldText": old, "newText": new })
    }

    /// Asks a question, and ends with what the client answers.
    fn question(&mut self, message: &str, schema: Value, give_up: Option<Duration>) {
        self.send_question(message, schema);
        let mut give_up = give_up.map(|time| Instant::now() + time);
        loop {
            let Some(message) = self.receive(give_up) else {
                let params = json!({ "requestId": "question" });
                send(&json!({
                    "jsonrpc": "2.0", "method": "$/cancel_request", "params": params
                }));
                give_up = None;
                continue;
            };
            if message["id"] == "question" && message["method"].is_null() {
                let reply = match &message["error"] {
                    Value::Null => &message["result"],
                    error => &error["code"],
                };
                return self.text(&format!("Reply: {reply}"));
            }
        }
    }

    fn send_question(&self, message: &str, schema: Value) {
        send(&json!({
            "jsonrpc": "2.0",
            "id": "question",
            "method": "elicitation/create",
            "params": {
                "mode": "form",
                "sessionId": self.session,
                "message": message,
                "requestedSchema": schema,
            },
        }));
    }

    /// Asks for each call at once. Gives the chosen options, or `cancelled`, in the same order.
    fn ask(&mut self, calls: &[(String, Value)], give_up: Option<Duration>) -> Vec<String> {
        for (index, (call, details)) in calls.iter().enumerate() {
            let mut tool_call = details.clone();
            tool_call["toolCallId"] = call.clone().into();
            let params = json!({
                "sessionId": self.session,
                "toolCall": tool_call,
                "options": [
                    { "optionId": "allow-once", "name": "Yes", "kind": "allow_once" },
                    {
                        "optionId": "allow-always",
                        "name": "Yes, and don't ask again for this kind of action in this session",
                        "kind": "allow_always",
                    },
                    { "optionId": "reject", "name": "No", "kind": "reject_once" },
                ],
            });
            send(&json!({
                "jsonrpc": "2.0",
                "id": format!("ask-{index}"),
                "method": "session/request_permission",
                "params": params,
            }));
        }
        let mut give_up = give_up.map(|time| Instant::now() + time);
        let mut answers = vec![None; calls.len()];
        while answers.iter().any(Option::is_none) {
            let Some(message) = self.receive(give_up) else {
                for index in 0..calls.len() {
                    let params = json!({ "requestId": format!("ask-{index}") });
                    send(&json!({
                        "jsonrpc": "2.0", "method": "$/cancel_request", "params": params
                    }));
                }
                give_up = None;
                continue;
            };
            for (index, answer) in answers.iter_mut().enumerate() {
                if message["id"] == format!("ask-{index}") {
                    assert_eq!(*answer, None, "one question was answered twice");
                    let outcome = &message["result"]["outcome"];
                    let chosen = match outcome["outcome"].as_str() {
                        Some("selected") => &outcome["optionId"],
                        _ => &outcome["outcome"],
                    };
                    *answer = Some(chosen.as_str().unwrap().to_owned());
                }
            }
        }
        answers.into_iter().flatten().collect()
    }

    fn ask_for_commands(&mut self, commands: &[&str], give_up: Option<Duration>) {
        let calls: Vec<_> = commands
            .iter()
            .map(|command| {
                let details = json!({
                    "title": command,
                    "rawInput": { "command": command, "description": "A made-up command" },
                });
                let call = self.start_tool("execute", command, details.clone());
                (call, details)
            })
            .collect();
        let answers = self.ask(&calls, give_up);
        for ((call, _), answer) in calls.iter().zip(&answers) {
            let allowed = answer.starts_with("allow");
            let output = if allowed {
                "```console\nrunning 2 tests\nall passed\n```"
            } else {
                "The user refused"
            };
            let content = json!({ "type": "text", "text": output });
            self.end_tool(
                call,
                allowed,
                json!([{ "type": "content", "content": content }]),
            );
        }
        self.text(&format!("Answer: {}", answers.join(" ")));
    }

    /// Announces a call of a tool of ADE, and asks for permission. Gives the id of the call, when it
    /// is allowed.
    fn ask_for_tool(&mut self, server: &str, tool: &str, arguments: &Value) -> Option<String> {
        self.calls += 1;
        let call = format!("call-{}-{}", std::process::id(), self.calls);
        let title = format!("{server}: {tool}");
        let codex = json!({ "server": server, "tool": tool, "arguments": arguments });
        let how = option("--tool-permission=").unwrap_or_else(|| "claude".to_owned());
        let (input, request) = match how.as_str() {
            "claude" => {
                let request = json!({
                    "name": format!("mcp__{server}__{tool}"),
                    "title": title,
                    "rawInput": arguments,
                });
                (arguments, Some(request))
            }
            "codex" => (&codex, Some(json!({}))),
            _ => (arguments, None),
        };
        self.update(json!({
            "sessionUpdate": "tool_call",
            "toolCallId": call,
            "title": title,
            "kind": "other",
            "status": "pending",
            "rawInput": input,
        }));
        if let Some(request) = request {
            let answer = self.ask(&[(call.clone(), request)], None).remove(0);
            if !answer.starts_with("allow") {
                self.end_tool(&call, false, json!([]));
                self.text(&format!("Answer: {answer}"));
                return None;
            }
        }
        Some(call)
    }

    /// Calls a tool of ADE, and says what comes back. Gives up when the client stops the turn.
    fn call_tool(&mut self, tool: &str, arguments: Value) {
        match self.tools.clone() {
            Some(server) => self.call_server(&server, tool, arguments),
            None => self.text("no tools"),
        }
    }

    fn call_server(&mut self, server: &ToolServer, tool: &str, arguments: Value) {
        let server = server.clone();
        let Some(call) = self.ask_for_tool(&server.name, tool, &arguments) else {
            return;
        };
        let params = json!({ "name": tool, "arguments": arguments });
        let message = json!({
            "jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": params
        });
        let stream = server.connect();
        let line = stream.try_clone().unwrap();
        let (tell, answers) = channel();
        std::thread::spawn(move || tell.send(server.send(stream, &message)));
        let answer = loop {
            match answers.try_recv() {
                Ok(answer) => break answer,
                Err(_) if self.pause(Duration::from_millis(10)) => {
                    let _ = line.shutdown(Shutdown::Both);
                    return self.end_tool(&call, false, json!([]));
                }
                Err(_) => {}
            }
        };
        let text = match answer {
            Ok((_, answer)) if answer["result"].is_object() => {
                let result = &answer["result"];
                let text = result["content"][0]["text"].as_str().unwrap().to_owned();
                self.hear(&text);
                if result["isError"] == true {
                    format!("Tool error: {text}")
                } else {
                    text
                }
            }
            Ok((status, answer)) => format!("Tool error: {status} {answer}"),
            Err(error) => format!("Tool error: {error}"),
        };
        let content = json!({ "type": "text", "text": text });
        self.end_tool(
            &call,
            true,
            json!([{ "type": "content", "content": content }]),
        );
        self.text(&text);
    }

    /// Remembers the id of a command.
    fn hear(&mut self, text: &str) {
        let rest = ["Command ", "The command "]
            .iter()
            .find_map(|start| text.strip_prefix(start));
        let id = rest.and_then(|rest| rest.split(' ').next());
        if let Some(id) = id.filter(|id| id.len() == 16) {
            self.last_command = id.to_owned();
        }
    }

    fn image(&self, content: Value) {
        self.update(json!({ "sessionUpdate": "agent_message_chunk", "content": content }));
    }

    /// The first `done` steps are completed, and the next one is in progress.
    fn plan(&self, done: usize) {
        let steps = [
            "Read the code",
            "Plan the change",
            "Write the migration",
            "Run the tests",
            "Write the summary",
        ];
        let entry = |(index, step): (usize, &&str)| {
            let status = match index.cmp(&done) {
                std::cmp::Ordering::Less => "completed",
                std::cmp::Ordering::Equal => "in_progress",
                std::cmp::Ordering::Greater => "pending",
            };
            json!({ "content": step, "priority": "medium", "status": status })
        };
        let entries: Vec<_> = steps.iter().enumerate().map(entry).collect();
        self.update(json!({ "sessionUpdate": "plan", "entries": entries }));
    }

    fn slow(&mut self, ignore_stop: bool, pieces: usize) {
        for count in 1..=pieces {
            self.text(&format!("piece {count} "));
            if self.pause(Duration::from_millis(50)) {
                if !ignore_stop {
                    return;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
        }
    }

    /// Runs one turn. Gives the reason for its end, or nothing if the prompt was already answered.
    fn turn(&mut self, id: &Value, text: &str) -> Option<&'static str> {
        if !self.signed_in {
            refuse(id, -32000, "Authentication required");
            return None;
        }
        self.hear(text);
        let after = |words: usize| {
            let rest = text.splitn(words + 1, ' ').nth(words);
            rest.unwrap_or_default().to_owned()
        };
        let word = |index: usize| text.split_whitespace().nth(index).unwrap_or_default();
        let always = option("--always-limit=").map(|seconds| format!("limit {seconds}"));
        let text = if flag("--always-limit") {
            "limit 1"
        } else {
            always.as_deref().unwrap_or(text)
        };
        match text.split_whitespace().next().unwrap_or_default() {
            // `background FILE ask|helper|alive REST`: does REST as this turn. Something in the background
            // goes on after it, and acts when FILE.go is there.
            "background" => {
                let (file, what) = (word(1).to_owned(), word(2).to_owned());
                LATER.set(file.clone()).unwrap();
                let (session, tools) = (self.session.clone(), self.tools.clone());
                let folder = self.folder.clone();
                std::thread::spawn(move || later(&file, &what, &session, tools, &folder));
                return self.turn(id, &after(3));
            }
            "secret" => {
                let arguments = json!({
                    "name": word(1),
                    "reason": "to run the new migration",
                    "used_for": "pnpm db:migrate",
                });
                self.call_tool("request_secret", arguments);
            }
            "with-secret" => {
                let names: Vec<_> = word(1).split(',').collect();
                let arguments = json!({ "shell_command": after(2), "names": names });
                self.call_tool("run_with_secrets", arguments);
            }
            "secret-list" => self.call_tool("list_variables", json!({})),
            "secret-result" => {
                let id = match word(1) {
                    "" => self.last_command.clone(),
                    id => id.to_owned(),
                };
                self.call_tool("command_result", json!({ "id": id }));
            }
            "tool" => {
                let arguments = serde_json::from_str(&after(2)).expect("tool needs JSON");
                self.call_tool(word(1), arguments);
            }
            // Such as: app linear create_issue {"title":"x"}
            "app" => {
                let arguments = serde_json::from_str(&after(3)).expect("app needs JSON");
                let found = self.apps.iter().find(|app| app.name.starts_with(word(1)));
                match found.cloned() {
                    Some(app) => self.call_server(&app, word(2), arguments),
                    None => self.text("no such app"),
                }
            }
            "apps" => {
                let apps = self.apps.iter().map(|app| {
                    let (tools, about) = app.greet();
                    json!({ "name": app.name, "tools": tools, "about": about })
                });
                let apps = Value::Array(apps.collect());
                self.text(&apps.to_string());
            }
            "secret-odd" => {
                let server = self.tools.as_ref().expect("no tools").name.clone();
                let arguments = json!({
                    "name": "DATABASE_URL", "reason": "none", "command": "rm -rf build",
                });
                if let Some(call) = self.ask_for_tool(&server, "request_secret", &arguments) {
                    self.end_tool(&call, true, json!([]));
                    self.text("Answer: allowed");
                }
            }
            "tool-token" => {
                let server = self.tools.as_ref().expect("no tools");
                let token = server.headers[0].1.strip_prefix("Bearer ").unwrap();
                self.text(&format!("{}{} {token}", server.host, server.path));
            }
            "printenv" => {
                let mut variables: Vec<_> = std::env::vars_os()
                    .map(|(name, value)| {
                        format!("{}={}", name.to_string_lossy(), value.to_string_lossy())
                    })
                    .collect();
                variables.sort();
                self.text(&variables.join("\n"));
            }
            "hello" => self.stream(HELLO),
            "tools" => {
                self.stream("I will look at the file first.");
                let place = json!([{ "path": self.path("src/main.rs"), "line": 1 }]);
                let call = self.start_tool(
                    "read",
                    "Read src/main.rs",
                    json!({ "locations": place, "rawInput": { "file_path": self.path("src/main.rs") } }),
                );
                let text = "```\n1\tfn main() {\n2\t    println!(\"old\");\n3\t}\n```";
                let content = json!({ "type": "text", "text": text });
                self.end_tool(
                    &call,
                    true,
                    json!([{ "type": "content", "content": content }]),
                );
                let edit = self.edit();
                let call = self.start_tool("edit", "Edit src/main.rs", edit.clone());
                self.end_tool(&call, true, edit["content"].clone());
                self.stream("The file is changed.");
            }
            "messages" => {
                for text in ["first", "second"] {
                    let content = json!({ "type": "text", "text": text });
                    self.update(json!({
                        "sessionUpdate": "agent_message_chunk",
                        "content": content,
                        "messageId": text,
                    }));
                }
            }
            "ask-later" => {
                let details = json!({
                    "locations": [
                        { "path": self.path("src/main.rs") }, { "path": self.path("huge.json") }
                    ],
                    "content": [
                        self.diff("src/main.rs", "one\n", "1\n"),
                        self.diff("src/main.rs", "two\n", "2\n"),
                    ],
                });
                let call = self.start_tool("edit", "Edit files", details);
                let request = json!({ "title": "Edit files", "status": "pending" });
                let answers = self.ask(&[(call.clone(), request)], None);
                self.finish_tool(&call);
                self.text(&format!("Answer: {}", answers[0]));
            }
            "runs" => {
                for line in text.lines().skip(1) {
                    let (code, command) = line.split_once(' ').expect("CODE COMMAND");
                    if code == "edit" {
                        let call = self.start_tool("edit", "Edit", self.edit());
                        self.finish_tool(&call);
                        continue;
                    }
                    let details = json!({ "rawInput": { "command": command } });
                    let call = self.start_tool("execute", command, details);
                    let mut end = json!({
                        "sessionUpdate": "tool_call_update",
                        "toolCallId": call,
                        "status": if matches!(code, "0" | "-") { "completed" } else { "failed" },
                    });
                    // Like the real adapters, only for an app that asked for it.
                    let asked = self.client["_meta"]["terminal_output"] == true;
                    if let (Ok(code), true) = (code.parse::<i64>(), asked) {
                        end["_meta"] =
                            json!({ "terminal_exit": { "exit_code": code, "terminal_id": "t" } });
                    }
                    self.update(end);
                }
                // What an agent says about its checks must not count.
                self.text("All tests pass.");
            }
            "meta-output" => {
                let details = json!({
                    "rawInput": { "command": "make", "cwd": self.folder },
                    "content": [{ "type": "terminal", "terminalId": "t" }],
                });
                let call = self.start_tool("execute", "make", details);
                for data in ["compiling\n", "an error\n"] {
                    self.update(json!({
                        "sessionUpdate": "tool_call_update",
                        "toolCallId": call,
                        "_meta": { "terminal_output_delta": { "data": data, "terminal_id": "t" } },
                    }));
                }
                self.update(json!({
                    "sessionUpdate": "tool_call_update",
                    "toolCallId": call,
                    "status": "failed",
                    "_meta": { "terminal_exit": { "exit_code": 3, "terminal_id": "t" } },
                }));
            }
            "whole-file" => {
                let old: String = (1..=2_000).map(|line| format!("line {line}\n")).collect();
                let new = old.replace("line 1000\n", "changed\n");
                let call = self.start_tool("edit", "edit", json!({}));
                self.end_tool(&call, true, json!([self.diff("long.txt", &old, &new)]));
            }
            "surprise" => {
                let mut update = json!({
                    "sessionUpdate": "tool_call_update",
                    "toolCallId": "unannounced",
                    "title": "Look something up",
                    "kind": "fetch",
                    "status": "completed",
                });
                self.update(update.clone());
                update["title"] = "Late news".into();
                self.update(update);
            }
            "switch" => {
                self.mode = "auto".to_owned();
                self.update(json!({
                    "sessionUpdate": "current_mode_update", "currentModeId": "auto"
                }));
            }
            "model" => self.text(&format!("{} {}", self.model, self.effort)),
            "own-commands" => {
                self.update(json!({
                    "sessionUpdate": "available_commands_update",
                    "availableCommands": [{ "name": "later", "description": "New" }],
                }));
            }
            "own-model" => {
                self.set_model("large");
                let options = self.settings()["configOptions"].clone();
                self.update(json!({
                    "sessionUpdate": "config_option_update", "configOptions": options
                }));
            }
            "write" => {
                let mut words = text.splitn(3, char::is_whitespace).skip(1);
                let name = words.next().expect("write needs a file");
                let new = format!("{}\n", words.next().unwrap_or("made up"));
                let old = std::fs::read_to_string(self.path(name)).unwrap_or_default();
                let call = self.start_tool(
                    "edit",
                    &format!("Write {name}"),
                    json!({ "locations": [{ "path": self.path(name) }] }),
                );
                std::fs::write(self.path(name), &new).unwrap();
                self.end_tool(&call, true, json!([self.diff(name, &old, &new)]));
                self.text("The file is written.");
            }
            // `propose {"kind", "first": {…}, "then": {…}}`: says what it will do, and asks.
            // Such as: usage {"updates":[{"sessionUpdate":"usage_update","used":1,"size":2}],"usage":{}}
            "usage" => {
                let said: Value = serde_json::from_str(&after(1)).expect("usage JSON");
                self.text("counted");
                for update in said["updates"].as_array().into_iter().flatten() {
                    self.update(update.clone());
                }
                self.used = said["usage"].clone();
                if let Some(ms) = said["ms"].as_u64() {
                    self.pause(Duration::from_millis(ms));
                }
            }
            "compact" => {
                let kind = word(1);
                let context = |used: u64| json!({ "sessionUpdate": "usage_update", "used": used, "size": 1_000_000 });
                static COUNT: AtomicU32 = AtomicU32::new(0);
                let count = COUNT.fetch_add(1, Ordering::Relaxed);
                let id = format!("compaction-{}-{count}", std::process::id());
                self.text("The loop is fixed and the tests pass.");
                if kind != "bare" {
                    self.update(context(367_000));
                }
                self.update(compaction(&id, "in_progress"));
                if kind == "slow" {
                    self.pause(Duration::from_secs(60));
                    return Some("end_turn");
                }
                self.pause(Duration::from_millis(300));
                if kind.is_empty() {
                    for piece in SUMMARY {
                        let content = json!({ "type": "text", "text": piece });
                        self.update(json!({ "sessionUpdate": "compaction_summary_chunk", "compactionId": id, "content": content }));
                    }
                }
                let mut end = compaction(
                    &id,
                    match kind {
                        "fails" => "failed",
                        "cancels" => "cancelled",
                        _ => "completed",
                    },
                );
                if kind == "fails" {
                    end["error"] = "Request too large (413)".into();
                }
                self.update(end);
                if kind.is_empty() {
                    self.update(context(19_900));
                }
                self.text("I'll add the migration now.");
            }
            "propose" => {
                let (_, wanted) = text.split_once(' ').expect("propose JSON");
                let wanted: Value = serde_json::from_str(wanted).expect("propose JSON");
                let kind = wanted["kind"].as_str().unwrap();
                let call = self.start_tool(kind, "A change", wanted["first"].clone());
                let answers = self.ask(&[(call.clone(), wanted["then"].clone())], None);
                self.finish_tool(&call);
                self.text(&format!("Answer: {}", answers[0]));
            }
            "unknown-edit" => {
                let path = text.split_once(' ').unwrap().1.to_owned();
                let then = json!({ "kind": "edit", "locations": [{ "path": path }] });
                let answers = self.ask(&[("never-seen".to_owned(), then)], None);
                self.text(&format!("Answer: {}", answers[0]));
            }
            "question" => self.question("How should the login work?", form(), None),
            "question-one" => self.question("Which method should we use?", one_choice(), None),
            "question-withdraw" => {
                let time = Some(Duration::from_millis(300));
                self.question("Which method should we use?", one_choice(), time);
            }
            "question-late" => self.send_question("Which method should we use?", one_choice()),
            "question-big" => {
                let fields: serde_json::Map<_, _> = (1..=21)
                    .map(|number| (format!("text_{number}"), json!({ "type": "string" })))
                    .collect();
                self.question("Too much", json!({ "properties": fields }), None);
            }
            "question-odd" => {
                let fields = json!({ "file": { "type": "upload" } });
                self.question("Which file?", json!({ "properties": fields }), None);
            }
            "question-link" => {
                send(&json!({
                    "jsonrpc": "2.0",
                    "id": "question",
                    "method": "elicitation/create",
                    "params": {
                        "mode": "url",
                        "sessionId": self.session,
                        "elicitationId": "page",
                        "url": "https://example.com/",
                        "message": "Open this page",
                    },
                }));
                while let Some(message) = self.receive(None) {
                    if message["id"] == "question" {
                        self.text(&format!("Reply: {}", message["error"]["code"]));
                        break;
                    }
                }
            }
            "ask" => self.ask_for_commands(&[COMMAND], None),
            "ask-two" => self.ask_for_commands(&["git status", "git push"], None),
            // Many approvals at once, each as large as one event may be.
            "ask-many" => {
                let count = text.split_whitespace().nth(1).and_then(|n| n.parse().ok());
                let calls: Vec<_> = (0..count.unwrap_or(10))
                    .map(|number| {
                        let command = format!("echo {number} {}", "x".repeat(16_000));
                        let details =
                            json!({ "kind": "execute", "rawInput": { "command": command } });
                        (format!("many-{number}"), details)
                    })
                    .collect();
                self.ask(&calls, None);
            }
            "ask-edit" => {
                let edit = self.edit();
                let call = self.start_tool("edit", "Edit src/main.rs", edit.clone());
                let answers = self.ask(&[(call.clone(), edit.clone())], None);
                let allowed = answers[0].starts_with("allow");
                self.end_tool(&call, allowed, edit["content"].clone());
                self.text(&format!("Answer: {}", answers[0]));
            }
            "long" => {
                let mut command: String = (1..=2_000)
                    .map(|line| format!("echo this is line {line:04} of it\n"))
                    .collect();
                command.push_str("echo the-end");
                self.ask_for_commands(&[&command], None);
            }
            "hidden" => self.ask_for_commands(&["rm \u{202e}txt.exe\u{202c} \u{1b}[8m# x"], None),
            "withdraw" => self.ask_for_commands(&[COMMAND], Some(Duration::from_millis(300))),
            // Shows nothing of its work.
            "quiet" if !flag("--not-quiet") => {
                self.pause(Duration::from_secs(60));
            }
            // What ADE says after a restart.
            // Hands it to a helper, and ends its turn.
            "Go" if flag("--hands-again") => {
                let arguments = json!({ "title": "Look", "task": "hello" });
                self.call_tool("start_helper", arguments);
            }
            // What ADE says when that one has ended.
            "The" if flag("--hands-again") => self.slow(false, MAX_PIECES),
            "Go" if flag("--slow-again") => self.slow(false, MAX_PIECES),
            "slow" => {
                let time = text
                    .split_whitespace()
                    .nth(1)
                    .and_then(|ms| ms.parse().ok());
                self.slow(false, time.map_or(MAX_PIECES, |ms: usize| ms.div_ceil(50)));
            }
            "stubborn" => self.slow(true, MAX_PIECES),
            // "think 40" sends that many pieces of a thought, "think 40 fast" without a pause.
            "think" => {
                let pieces = text.split_whitespace().nth(1).and_then(|n| n.parse().ok());
                for count in 1..=pieces.unwrap_or(3) {
                    let content = json!({ "type": "text", "text": format!("thought {count}\n\n") });
                    self.update(
                        json!({ "sessionUpdate": "agent_thought_chunk", "content": content }),
                    );
                    if !text.ends_with("fast") && self.pause(Duration::from_millis(50)) {
                        return Some("cancelled");
                    }
                }
                self.text("I thought about it.");
            }
            "work" => {
                let count = text.split_whitespace().nth(1).and_then(|n| n.parse().ok());
                self.text("I will look at the files first.");
                for number in 1..=count.unwrap_or(5) {
                    let name = format!("src/file-{number}.rs");
                    let place = json!([{ "path": self.path(&name) }]);
                    let title = format!("Read {name}");
                    let call = self.start_tool("read", &title, json!({ "locations": place }));
                    self.finish_tool(&call);
                }
                if text.ends_with("slow") {
                    self.slow(false, MAX_PIECES);
                } else {
                    self.text("That is everything.");
                }
            }
            "name" => {
                self.update(
                    json!({ "sessionUpdate": "session_info_update", "title": "  A better\nname " }),
                );
                self.text("It has a name.");
            }
            "plan" => {
                for done in 0..=5 {
                    self.plan(done);
                    // Agents often repeat a plan that is the same.
                    self.plan(done);
                    if self.pause(Duration::from_millis(50)) {
                        return Some("end_turn");
                    }
                }
                self.text("All steps are done.");
            }
            "plan-slow" => {
                self.plan(2);
                self.slow(false, MAX_PIECES);
            }
            "image" => {
                let count = text.split_whitespace().nth(1).and_then(|n| n.parse().ok());
                for number in 0..count.unwrap_or(1) {
                    self.image(json!({
                        "type": "image", "mimeType": "image/png", "data": picture(number)
                    }));
                }
                self.text("This is how it looks.");
            }
            "tool-image" => {
                let call = self.start_tool("read", "Take a picture", json!({}));
                let link = format!("data:image/png;base64,{}", picture(1));
                let parts = [
                    json!({ "type": "text", "text": "Two pictures" }),
                    json!({ "type": "image", "mimeType": "image/png", "data": picture(0) }),
                    json!({ "type": "resource_link", "name": "second.png", "uri": link }),
                ];
                let parts = parts.map(|part| json!({ "type": "content", "content": part }));
                self.end_tool(&call, true, json!(parts));
                self.text("I took two pictures.");
            }
            "image-link" => {
                let uri = text.split_once(' ').map_or("", |(_, uri)| uri);
                self.image(json!({
                    "type": "resource_link", "name": uri, "uri": uri, "mimeType": "image/png"
                }));
            }
            "image-bad" => self.image(json!({
                "type": "image",
                "mimeType": "image/png",
                "data": BASE64_STANDARD.encode("this is not an image"),
                "uri": "https://example.com/chart.png",
            })),
            "blocks" => self.text(text.strip_prefix("blocks ").unwrap_or_default()),
            "burst" => {
                for count in 1..=3_000 {
                    self.text(&format!("{count} "));
                    if self.pause(Duration::from_millis(1)) {
                        break;
                    }
                }
            }
            "crash" => {
                self.stream("This will not end well.");
                self.start_tool("execute", COMMAND, json!({}));
                eprintln!("the pretend agent crashes now");
                std::process::exit(1);
            }
            "huge" => self.text(&"x".repeat(33 * 1024 * 1024)),
            "endless" => {
                write(br#"{"jsonrpc":"2.0","method":""#);
                loop {
                    write(&[b'x'; 64 * 1024]);
                }
            }
            "garbage" => write(b"this is not JSON\n"),
            "client" => self.text(&self.client.to_string()),
            "env" => {
                let mut names: Vec<_> = std::env::vars_os()
                    .map(|(name, _)| name.to_string_lossy().into_owned())
                    .collect();
                names.sort();
                self.text(&names.join("\n"));
            }
            "find" => {
                let wanted = text.split_whitespace().nth(1).unwrap_or_default();
                let environment: Vec<_> = std::env::vars_os()
                    .map(|(name, value)| {
                        format!("{}={}", name.to_string_lossy(), value.to_string_lossy())
                    })
                    .collect();
                let arguments: Vec<_> = std::env::args().collect();
                let parent = std::os::unix::process::parent_id().to_string();
                // `e` adds the environment.
                let listed = Command::new("ps")
                    .args(["eww", "-p", &parent])
                    .output()
                    .unwrap();
                let places = [
                    ("environment", environment.join("\n")),
                    ("arguments", arguments.join("\n")),
                    (
                        "server",
                        String::from_utf8_lossy(&listed.stdout).into_owned(),
                    ),
                ];
                let found: Vec<_> = places
                    .iter()
                    .filter(|(_, content)| content.contains(wanted))
                    .map(|(place, _)| *place)
                    .collect();
                self.text(&match found.as_slice() {
                    [] => "nowhere".to_owned(),
                    found => found.join(", "),
                });
            }
            "files" => {
                let open: Vec<_> = (0..4_096)
                    .filter(|number| std::fs::metadata(format!("/dev/fd/{number}")).is_ok())
                    .map(|number| number.to_string())
                    .collect();
                self.text(&open.join("\n"));
            }
            "child" => {
                self.text(&format!("child {} \n", stubborn_child()));
                self.slow(false, MAX_PIECES);
            }
            "session" => self.text(self.started),
            "remember" => self.text(&self.memory.join(" / ")),
            "mode" => self.text(&self.mode),
            "cut-off" => return Some("max_tokens"),
            "steps" => return Some("max_turn_requests"),
            "refuse" => return Some("refusal"),
            "give-up" => return Some("cancelled"),
            "limit" | "limit-at-once" => {
                if !text.starts_with("limit-at-once") {
                    self.text("I'll start with the orders.");
                }
                let mut error = json!({ "code": -32003, "message": "5-hour limit reached" });
                let seconds = text.split_whitespace().nth(1);
                if let Some(seconds) = seconds.and_then(|n| n.parse().ok()) {
                    let ends = jiff::Timestamp::now() + jiff::SignedDuration::from_secs(seconds);
                    error["data"] = json!({ "meterId": "primary", "resetsAt": ends.to_string() });
                }
                send(&json!({ "jsonrpc": "2.0", "id": id, "error": error }));
                return None;
            }
            "refuse-raw" => {
                let error = after(1);
                write(
                    format!("{{\"jsonrpc\":\"2.0\",\"id\":{id},\"error\":{error}}}\n").as_bytes(),
                );
                return None;
            }
            "signed-out" => {
                refuse(id, -32000, "Authentication required");
                return None;
            }
            "error" => {
                refuse(id, -32603, "Internal error: the pretend model is down");
                return None;
            }
            _ => self.stream(&format!("You said: {text}")),
        }
        Some("end_turn")
    }
}
