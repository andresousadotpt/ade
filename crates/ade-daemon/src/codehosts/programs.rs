//! `gh` and `glab`, which the user may be signed in to. Both renew their sign-in themselves, and can
//! lose it when they are stopped in the middle, or when two of them renew it together. So ADE never
//! ends one, and runs one at a time. It only stops waiting.

use std::io::ErrorKind;
use std::pin::pin;
use std::process::Stdio;
use std::sync::Arc;

use axum::http::{HeaderMap, HeaderName, HeaderValue, StatusCode};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
use tokio::process::Command;
use tokio::sync::{Mutex, OwnedMutexGuard, oneshot};
use tokio::time::timeout;
use zeroize::Zeroizing;

use super::check_token;
use super::send::{Problem, Raw};
use crate::process::{LAST_OUTPUT, without_terminal};
use crate::secret::Secret;
use crate::{environment, log};

const MAX_TOKEN_ANSWER: usize = 4 * 1024;
const MAX_ANSWER: usize = 9 * 1024 * 1024;

/// What a program said, and whether it was content.
struct Said {
    text: Zeroizing<Vec<u8>>,
    is_ok: bool,
}

enum Failed {
    /// It is not installed.
    Missing,
    Other,
}

impl From<Failed> for Problem {
    fn from(failed: Failed) -> Self {
        match failed {
            Failed::Missing => Self::Program,
            Failed::Other => Self::Unreachable,
        }
    }
}

/// Each is held for as long as its program runs. All sign-ins of a program are in one file of it.
#[derive(Default)]
pub struct Programs {
    gh: Arc<Mutex<()>>,
    glab: Arc<Mutex<()>>,
}

/// Runs a program to its end, also when nobody waits for it any more. `kept` is free again then.
/// It reads `input`.
async fn run(
    program: &str,
    arguments: &[&str],
    input: Option<&str>,
    most: usize,
    kept: OwnedMutexGuard<()>,
) -> Result<Said, Failed> {
    let mut command = std::process::Command::new(program);
    command
        .args(arguments)
        .env_clear()
        .envs(environment::clean())
        // It must not ask anything, and must not look for news of itself.
        .env("GH_PROMPT_DISABLED", "1")
        .env("GH_NO_UPDATE_NOTIFIER", "1")
        .env("GLAB_CHECK_UPDATE", "false")
        .env("NO_PROMPT", "1")
        .env("NO_COLOR", "1")
        // Both read the repository of the folder that they start in.
        .current_dir("/")
        .stdin(match input {
            Some(_) => Stdio::piped(),
            None => Stdio::null(),
        })
        .stdout(Stdio::piped())
        // It can repeat anything.
        .stderr(Stdio::null());
    without_terminal(&mut command);
    let mut child = Command::from(command)
        .spawn()
        .map_err(|error| match error.kind() {
            ErrorKind::NotFound => Failed::Missing,
            _ => Failed::Other,
        })?;
    let out = child.stdout.take().ok_or(Failed::Other)?;
    if let (Some(mut to), Some(input)) = (child.stdin.take(), input) {
        let input = input.to_owned();
        // It can end without reading all. Its answer tells what happened.
        tokio::spawn(async move {
            let _ = to.write_all(input.as_bytes()).await;
        });
    }
    let (done, answer) = oneshot::channel();
    tokio::spawn(async move {
        let _kept = kept;
        let mut text = Zeroizing::new(Vec::with_capacity(8 * 1024));
        let (ended, fits) = {
            let mut reading = pin!(read_all(out, most, &mut text));
            tokio::select! {
                fits = &mut reading => (child.wait().await, fits),
                // Something that it started can keep its output open. That doesn't count.
                ended = child.wait() => (ended, timeout(LAST_OUTPUT, reading).await.unwrap_or(true)),
            }
        };
        let said = ended.ok().filter(|_| fits).map(|status| Said {
            text,
            is_ok: status.success(),
        });
        let _ = done.send(said);
    });
    answer.await.ok().flatten().ok_or(Failed::Other)
}

/// Whether it was not too long. It is read to its end in any case, or the program would wait.
async fn read_all(mut from: impl AsyncRead + Unpin, most: usize, text: &mut Vec<u8>) -> bool {
    let mut part = Zeroizing::new([0; 8 * 1024]);
    let mut fits = true;
    loop {
        match from.read(part.as_mut_slice()).await {
            Ok(0) => return fits,
            Err(_) => return false,
            Ok(count) if fits && text.len() + count <= most => {
                text.extend_from_slice(&part[..count]);
            }
            Ok(_) => fits = false,
        }
    }
}

impl Programs {
    /// The token of `gh` for github.com. `gh` renews it first when it is old. `login`: of this
    /// person, when `gh` has several.
    pub async fn gh_token(&self, login: Option<&str>) -> Result<Secret, Problem> {
        let kept = || Arc::clone(&self.gh).lock_owned();
        let arguments = ["auth", "token", "--hostname", "github.com"];
        if let Some(login) = login {
            let arguments = [&arguments[..], &["--user", login]].concat();
            let said = run("gh", &arguments, None, MAX_TOKEN_ANSWER, kept().await).await?;
            if let Some(token) = read_token(&said) {
                return Ok(token);
            }
            // An older one knows no users. Whose token it is will be checked.
        }
        let said = run("gh", &arguments, None, MAX_TOKEN_ANSWER, kept().await).await?;
        read_token(&said).ok_or_else(|| {
            // Never the text, because it can have a token in it.
            let (bytes, how) = (said.text.len(), if said.is_ok { "well" } else { "badly" });
            log(format_args!(
                "gh gave no token: it ended {how}, with {bytes} bytes"
            ));
            Problem::Ended
        })
    }

    /// Asks through `glab`, which prints the answer as it came.
    /// With a `body`, it makes something new.
    pub async fn glab(
        &self,
        address: &str,
        path: &str,
        body: Option<&str>,
    ) -> Result<Raw, Problem> {
        let host = glab_host(address).ok_or(Problem::Strange)?;
        let path = path.trim_start_matches('/');
        let mut arguments = vec!["api", "--hostname", host, "--include", "--method"];
        match body {
            None => arguments.push("GET"),
            Some(_) => arguments.extend([
                "POST",
                "--header",
                "Content-Type: application/json",
                "--input",
                "-",
            ]),
        }
        arguments.extend(["--", path]);
        let kept = Arc::clone(&self.glab).lock_owned().await;
        let said = run("glab", &arguments, body, MAX_ANSWER, kept).await?;
        // Without an answer it was not signed in, or there was no connection. It says so in words only.
        read_answer(&said.text).ok_or(if said.is_ok {
            Problem::Strange
        } else {
            Problem::Unreachable
        })
    }
}

/// Nothing when nobody is signed in.
fn read_token(said: &Said) -> Option<Secret> {
    let token = std::str::from_utf8(&said.text).ok()?.trim();
    let token = Secret::new(token.to_owned());
    (said.is_ok && check_token(&token).is_ok()).then_some(token)
}

/// The name of a code host for `glab`, which knows no address with a path.
pub fn glab_host(address: &str) -> Option<&str> {
    let (_, place) = address.split_once("://")?;
    (!place.contains('/')).then_some(place)
}

/// A line such as `HTTP/2.0 200 OK`, then the headers, an empty line, and the rest.
fn read_answer(text: &[u8]) -> Option<Raw> {
    let end = memchr::memmem::find(text, b"\r\n\r\n").or_else(|| {
        // Without any header, the empty line comes at once.
        memchr::memmem::find(text, b"\n\r\n").map(|at| at.saturating_sub(1))
    })?;
    let body = memchr::memmem::find(&text[end..], b"\n\r\n")? + end + 3;
    let head = std::str::from_utf8(&text[..end]).ok()?;
    let mut lines = head.lines();
    let first = lines.next()?;
    let status = first.strip_prefix("HTTP/")?.split(' ').nth(1)?;
    let mut headers = HeaderMap::new();
    for line in lines {
        let (name, value) = line.split_once(':')?;
        let name = HeaderName::from_bytes(name.trim().as_bytes()).ok()?;
        headers.append(name, HeaderValue::from_str(value.trim()).ok()?);
    }
    Some(Raw {
        status: StatusCode::from_bytes(status.as_bytes()).ok()?,
        headers,
        body: text[body..].to_vec(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_answer_of_glab_should_be_read_with_its_headers() {
        let text = b"HTTP/2.0 200 OK\nRatelimit-Remaining: 12\r\nX-Next-Page: 2\r\n\r\n{\"a\": \"\r\n\r\n\"}";
        let raw = read_answer(text).unwrap();
        assert_eq!(raw.status, 200);
        assert_eq!(raw.headers["x-next-page"], "2");
        assert_eq!(raw.headers["ratelimit-remaining"], "12");
        assert_eq!(raw.body, b"{\"a\": \"\r\n\r\n\"}");

        let raw = read_answer(b"HTTP/1.1 401 Unauthorized\n\r\n{}").unwrap();
        assert_eq!((raw.status.as_u16(), raw.headers.len()), (401, 0));
        assert_eq!(raw.body, b"{}");
        for text in [
            &b""[..],
            b"{}",
            b"glab: not signed in\n",
            b"HTTP/2.0 \n\r\n",
        ] {
            assert!(read_answer(text).is_none());
        }
    }
}
