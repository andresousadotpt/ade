//! The user's own `ssh`. ADE reads none of its settings, and never answers a question of it.

use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Mutex;
use std::time::Duration;

use anyhow::{Context, Result};
use futures_util::future::join;
use tokio::fs::File;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
use tokio::process::{Child, Command};
use tokio::runtime::Handle;

use crate::agents::lock;

/// Where `ssh` leads, as the user said it.
#[derive(Clone, Debug, PartialEq)]
pub struct Target {
    options: Vec<String>,
    host: String,
}

/// So much of what a command prints is kept.
const MAX_OUTPUT: usize = 1024 * 1024;
/// How long the last words may take after a command has ended.
const LAST_WORDS: Duration = Duration::from_secs(1);

/// Gets what a command prints.
pub type Said<'a> = &'a (dyn Fn(&[u8]) + Send + Sync);

/// A name of the settings of `ssh`, or `user@host`.
fn is_host(text: &str) -> bool {
    let fits = |c: u8| c.is_ascii_alphanumeric() || b"._-:%[]".contains(&c);
    let is_name = |part: &str| {
        (1..=255).contains(&part.len()) && !part.starts_with('-') && part.bytes().all(fits)
    };
    text.splitn(2, '@').all(is_name)
}

impl Target {
    /// Takes `hetzner-1`, `ade@hetzner-1`, or `ssh -p 2222 ade@hetzner-1`.
    pub fn parse(text: &str) -> Result<Self, String> {
        let mut words = text.split_whitespace().peekable();
        if words.peek() == Some(&"ssh") {
            words.next();
        }
        let (mut options, mut host) = (Vec::new(), None);
        while let Some(word) = words.next() {
            let Some(rest) = word.strip_prefix('-') else {
                if host.is_some() || !is_host(word) {
                    return Err(
                        "Give a name, user@host, or a command such as ssh -p 2222 user@host"
                            .to_owned(),
                    );
                }
                host = Some(word.to_owned());
                continue;
            };
            let (name, value) = rest.split_at(rest.chars().next().map_or(0, char::len_utf8));
            let value = match value {
                "" => words.next().unwrap_or_default(),
                value => value,
            };
            let fits = match name {
                "p" => value.parse::<u16>().is_ok_and(|port| port > 0),
                "l" | "J" => value.split(',').all(is_host),
                "i" => !value.is_empty() && !value.starts_with('-'),
                _ => {
                    return Err(format!(
                        "ADE takes only -p, -l, -i and -J of ssh, and not -{name}. Put the rest \
                         into the settings of ssh"
                    ));
                }
            };
            if !fits {
                return Err(format!("-{name} of ssh needs another value"));
            }
            options.extend([format!("-{name}"), value.to_owned()]);
        }
        let host = host.ok_or("Give the computer that ssh should reach")?;
        Ok(Self { options, host })
    }
}

/// As a shell would need it, for the user to read and to copy.
fn quoted(word: &str) -> String {
    let plain = |c: char| c.is_ascii_alphanumeric() || "._-@:%/=,+".contains(c);
    if !word.is_empty() && word.chars().all(plain) {
        word.to_owned()
    } else {
        format!("'{}'", word.replace('\'', "'\\''"))
    }
}

/// What goes to the input of a command.
pub enum Input {
    Text(Vec<u8>),
    File(PathBuf),
}

impl Input {
    pub fn none() -> Self {
        Self::Text(Vec::new())
    }
}

/// What came out of a command.
pub struct Ran {
    pub output: String,
    pub errors: String,
    /// 255 when it is a problem of `ssh` itself. None when a signal ended it.
    pub code: Option<i32>,
}

impl Ran {
    /// Why it failed, for the user. The last line of its errors says it best.
    pub fn problem(&self) -> Option<String> {
        match self.code {
            Some(0) => None,
            Some(255) => Some(problem(&self.errors)),
            _ => {
                let last = self.errors.lines().rfind(|line| !line.trim().is_empty());
                let words = last.unwrap_or("The command on the other computer failed");
                Some(words.trim().to_owned())
            }
        }
    }
}

/// One connection for several commands. It ends with this.
pub struct Ssh {
    target: Target,
    /// Only for this user. Its path has to be short, because it is the address of a socket.
    folder: PathBuf,
}

impl Ssh {
    pub fn new(target: Target) -> Result<Self> {
        let name = format!("ade-{}", crate::random_hex::<6>()?);
        let folder = Path::new("/tmp").join(name);
        std::fs::DirBuilder::new()
            .mode(0o700)
            .create(&folder)
            .context("cannot make a folder for ssh")?;
        Ok(Self { target, folder })
    }

    fn arguments(&self) -> Vec<String> {
        let socket = self.folder.join("s");
        let options = [
            // It can ask nothing. The settings of the user can't accept a new or changed key, either.
            "BatchMode=yes".to_owned(),
            "StrictHostKeyChecking=yes".to_owned(),
            "VerifyHostKeyDNS=no".to_owned(),
            "NoHostAuthenticationForLocalhost=no".to_owned(),
            "ConnectTimeout=15".to_owned(),
            "ServerAliveInterval=15".to_owned(),
            "ClearAllForwardings=yes".to_owned(),
            "ForwardAgent=no".to_owned(),
            "ForwardX11=no".to_owned(),
            "ControlMaster=auto".to_owned(),
            format!("ControlPath={}", socket.display()),
            "ControlPersist=60".to_owned(),
        ];
        let options = options.into_iter().flat_map(|one| ["-o".to_owned(), one]);
        let mut all = vec!["-T".to_owned()];
        all.extend(options);
        all.extend(self.target.options.iter().cloned());
        all
    }

    /// What `run` starts, in one line.
    pub fn command(&self, remote: &str) -> String {
        let mut words = vec!["ssh".to_owned()];
        words.extend(self.arguments().iter().map(|word| quoted(word)));
        words.extend([quoted(&self.target.host), quoted(remote)]);
        words.join(" ")
    }

    /// Runs a command on the other computer. `said` gets everything that it prints, as it comes.
    pub async fn run(&self, remote: &str, input: Input, said: Said<'_>) -> Result<Ran> {
        let mut command = std::process::Command::new("ssh");
        for name in crate::process::own_variables() {
            command.env_remove(name);
        }
        // The one that `ssh` starts for a computer in between (-J) doesn't get the options above.
        command.env("SSH_ASKPASS_REQUIRE", "never");
        // An older ssh doesn't know that one. This one answers nothing.
        command.env("SSH_ASKPASS", "/usr/bin/false");
        crate::process::without_terminal(&mut command);
        let child = Command::from(command)
            .args(self.arguments())
            .arg(&self.target.host)
            .arg(remote)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .context("cannot start ssh")?;
        let mut child = Collected(Some(child));
        let child = child.0.as_mut().expect("it was just put there");
        let mut stdin = child.stdin.take().expect("it is a pipe");
        let give = async move {
            // A command that ends early doesn't read all of it. Its own words say why.
            let _ = match input {
                Input::Text(text) => stdin.write_all(&text).await,
                Input::File(path) => match File::open(&path).await {
                    Ok(mut file) => tokio::io::copy(&mut file, &mut stdin).await.map(|_| ()),
                    Err(error) => Err(error),
                },
            };
            let _ = stdin.shutdown().await;
        };
        let (output, errors) = (Mutex::default(), Mutex::default());
        let words = join(
            read(child.stdout.take(), &output, said),
            read(child.stderr.take(), &errors, said),
        );
        let work = join(child.wait(), give);
        tokio::pin!(words, work);
        let mut heard = false;
        let ended = loop {
            tokio::select! {
                (ended, ()) = &mut work => break ended,
                _ = &mut words, if !heard => heard = true,
            }
        };
        if !heard {
            // The connection that stays for the next command could keep these open.
            let _ = tokio::time::timeout(LAST_WORDS, words).await;
        }
        let text = |from: &Mutex<Vec<u8>>| String::from_utf8_lossy(&lock(from)).into_owned();
        Ok(Ran {
            output: text(&output),
            errors: text(&errors),
            code: ended.context("ssh did not end")?.code(),
        })
    }
}

/// A process that is collected also when nobody waits for it any more. Tokio can miss the end of one
/// that is dropped, and it then stays in the list of the system until another one ends.
struct Collected(Option<Child>);

impl Drop for Collected {
    fn drop(&mut self) {
        let Some(mut child) = self.0.take() else {
            return;
        };
        let _ = child.start_kill();
        if let Ok(runtime) = Handle::try_current() {
            runtime.spawn(async move { child.wait().await });
        }
    }
}

impl Ssh {
    /// Ends the connection. The next command makes a new one.
    pub async fn end(&self) {
        if let Some(command) = self.ending() {
            said_end(Command::from(command).status().await);
        }
    }

    fn ending(&self) -> Option<std::process::Command> {
        let socket = self.folder.join("s");
        socket.exists().then(|| {
            let mut command = std::process::Command::new("ssh");
            command
                .arg("-o")
                .arg(format!("ControlPath={}", socket.display()))
                .args(["-O", "exit"])
                .arg(&self.target.host)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null());
            command
        })
    }
}

fn said_end(end: std::io::Result<std::process::ExitStatus>) {
    if let Err(error) = end {
        crate::log(format_args!("cannot end a connection of ssh: {error}"));
    }
}

async fn read(from: Option<impl AsyncRead + Unpin>, to: &Mutex<Vec<u8>>, said: Said<'_>) {
    let mut from = from.expect("it is a pipe");
    let mut part = vec![0; 8 * 1024];
    while let Ok(count @ 1..) = from.read(&mut part).await {
        said(&part[..count]);
        let mut all = lock(to);
        let room = MAX_OUTPUT.saturating_sub(all.len());
        all.extend_from_slice(&part[..count.min(room)]);
    }
}

impl Drop for Ssh {
    fn drop(&mut self) {
        // Without this, the connection ends after a minute.
        if let Some(mut command) = self.ending() {
            said_end(command.status());
        }
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

/// What is wrong, when `ssh` itself says it.
pub fn problem(errors: &str) -> String {
    let has = |text: &str| errors.contains(text);
    let words = if has("REMOTE HOST IDENTIFICATION HAS CHANGED") {
        "This computer shows another key than the last time. Someone could be in between. Find out \
         why before you go on. ADE does not accept it"
    } else if has("Host key verification failed") {
        "ssh has never connected to this computer. Connect once in a terminal, and compare the \
         fingerprint that it shows. Then try again"
    } else if has("Permission denied") || has("Too many authentication failures") {
        "This computer does not let you in without a question. ADE can't type a password. Use a key \
         that ssh can use alone, or Tailscale SSH, and check the name of the user"
    } else if has("Could not resolve hostname") {
        "ssh does not know a computer with this name"
    } else if has("timed out") || has("No route to host") || has("unreachable") {
        "This computer does not answer"
    } else if has("Connection refused") {
        "This computer has no SSH server at this port"
    } else {
        "ssh could not connect. The log has its words"
    };
    words.to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_host_should_be_read_in_the_ways_that_people_type_it() {
        let read = |text: &str| Target::parse(text).unwrap();
        assert_eq!(read(" hetzner-1 ").host, "hetzner-1");
        assert_eq!(read("ssh ade@203.0.113.24").host, "ade@203.0.113.24");
        let long = read("ssh -p2222 -i ~/key -J jump@gate:22,other ade@box");
        assert_eq!(long.host, "ade@box");
        assert_eq!(
            long.options.join(" "),
            "-p 2222 -i ~/key -J jump@gate:22,other"
        );
        assert_eq!(read("ssh box -p 22"), read("box -p 22"));
    }

    #[test]
    fn a_host_should_not_start_anything_else() {
        for wrong in [
            "",
            "ssh",
            "two hosts",
            "box;ls",
            "box`ls`",
            "$(ls)",
            "-oProxyCommand=ls box",
            "ssh -o ProxyCommand=ls box",
            "ssh -F file box",
            "ssh -p none box",
            "ssh -p 0 box",
            "ssh -J -oProxyCommand=ls box",
            "ssh -i -v box",
            "ade@-oProxyCommand=ls",
            "-",
            "box -p",
        ] {
            assert!(Target::parse(wrong).is_err(), "{wrong}");
        }
    }

    #[test]
    fn the_command_should_be_one_that_a_shell_understands() {
        let ssh = Ssh::new(Target::parse("ade@box").unwrap()).unwrap();
        let command = ssh.command("echo it's here");
        assert!(command.starts_with("ssh -T -o BatchMode=yes "), "{command}");
        assert!(
            command.ends_with("ade@box 'echo it'\\''s here'"),
            "{command}"
        );
        let folder = ssh.folder.clone();
        assert!(folder.exists());
        drop(ssh);
        assert!(!folder.exists());
    }

    #[test]
    fn a_changed_key_should_not_be_called_an_unknown_one() {
        let changed =
            "@ WARNING: REMOTE HOST IDENTIFICATION HAS CHANGED! @\nHost key verification failed.";
        assert!(problem(changed).contains("another key"));
        assert!(problem("Host key verification failed.").contains("fingerprint"));
    }
}
