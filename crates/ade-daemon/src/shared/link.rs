//! Talks to the doors of other machines: asks for their changes, gives them ours, and joins a group.
//!
//! Nothing that another machine says counts before its signature was checked. The first request has
//! no changes in it, so that nothing is given to something else that has the address now.

use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result, ensure};
use ed25519_dalek::SigningKey;
use hmac::{Hmac, KeyInit, Mac};
use http_body_util::{BodyExt, Full, Limited};
use hyper::body::{Bytes, Incoming};
use hyper::client::conn::http1::SendRequest;
use hyper::{HeaderMap, Request, StatusCode};
use hyper_util::rt::TokioIo;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::Sha256;
use tokio::net::TcpStream;
use tokio::time::timeout;

use super::change::{ANSWER, Entry, Signed, request_to, sign, verify};
use super::log::{Batch, Log, Numbers, Offer};
use crate::hex;

/// How long a machine gets to connect, and for each answer.
const PATIENCE: Duration = Duration::from_secs(10);
/// How much one side gives at a time. Written down, it can take twice as much.
pub const ROOM: usize = 1024 * 1024;
pub const MAX_BODY: usize = 4 * 1024 * 1024;
/// At the most that a group can hold, a machine needs fewer.
const MAX_ROUNDS: usize = 2_000;

pub const SYNC: &str = "/machine/sync";
pub const JOIN: &str = "/machine/join";
pub const PASS: &str = "/machine/pass";
pub const LINK: &str = "/machine/link";
/// Who signed the body, and the signature. The body itself is the JSON that was signed.
pub const MACHINE: &str = "ade-machine";
pub const SIGNATURE: &str = "ade-signature";
/// Shows that someone has an invitation.
pub const PROOF: &str = "ade-proof";

/// A machine with its key.
#[derive(Clone)]
pub struct Me {
    pub key: Arc<SigningKey>,
    pub id: String,
}

#[derive(Serialize, Deserialize)]
pub struct Challenge {
    pub machine: String,
    pub challenge: String,
}

#[derive(Serialize, Deserialize)]
pub struct Sync {
    pub to: String,
    pub challenge: String,
    pub nonce: String,
    pub group: String,
    pub offer: Offer,
    /// Machines of which it takes nothing more.
    pub full: BTreeSet<String>,
    pub changes: Vec<Signed>,
}

#[derive(Serialize, Deserialize)]
pub struct Join {
    pub to: String,
    /// The one that wants to join. Without it, someone on the way could put their own name to an
    /// invitation that is meant for another computer.
    pub from: String,
    pub challenge: String,
    pub nonce: String,
    pub name: String,
    pub addresses: Vec<String>,
    #[serde(default)]
    pub client: bool,
}

/// What a machine says about itself.
pub struct Card {
    pub name: String,
    pub addresses: Vec<String>,
    pub client: bool,
}

/// Asks for a pass for the app.
#[derive(Serialize, Deserialize)]
pub struct AskPass {
    pub to: String,
    pub challenge: String,
    pub nonce: String,
}

#[derive(Serialize, Deserialize)]
pub struct GivePass {
    pub to: String,
    pub nonce: String,
    /// None when the user has not allowed it.
    pub pass: Option<String>,
    pub expires_at: Option<i64>,
}

/// What an agent wants on the other machine. `links` knows what can be in `ask`.
#[derive(Serialize, Deserialize)]
pub struct AskLink {
    pub to: String,
    pub challenge: String,
    pub nonce: String,
    pub ask: Value,
}

/// The answer, or why there is none, in words for the agent and the user.
#[derive(Serialize, Deserialize)]
pub struct TellLink {
    pub to: String,
    pub nonce: String,
    pub ok: Option<Value>,
    pub no: Option<String>,
}

pub type Told = Result<Value, String>;

/// What each answer has: who asked, and the random text of that request. It makes an old answer
/// worthless, also for someone who can repeat an old challenge.
#[derive(Deserialize)]
struct Meant {
    to: String,
    nonce: String,
}

/// The answer to the first two.
#[derive(Default, Serialize, Deserialize)]
pub struct Reply {
    pub to: String,
    pub nonce: String,
    pub group: String,
    pub offer: Offer,
    pub full: BTreeSet<String>,
    pub changes: Vec<Signed>,
    /// There is more than fits.
    pub more: bool,
    /// The one that asked is not in the group any more. The name of who removed it, and nothing
    /// else in this answer.
    pub removed_by: Option<String>,
}

/// Why two machines could not copy. The words are for the user.
#[derive(Debug, PartialEq)]
pub enum Problem {
    Silent,
    Another,
    Refused,
    Wrong,
    Stuck,
    /// This machine was removed, by the one with this name.
    Removed(String),
}

impl Problem {
    pub fn words(&self) -> &'static str {
        match self {
            Self::Silent => "It does not answer",
            Self::Another => "Something else answers at its address",
            Self::Refused => "It does not let this computer in",
            Self::Wrong => "ADE cannot read its answer. It may have another version",
            Self::Stuck => "It does not take every change. It may have another version",
            Self::Removed(_) => "It has removed this computer",
        }
    }
}

/// The name and the port of `http://name:port`.
pub fn parse_address(address: &str) -> Option<(&str, u16)> {
    let (name, port) = address.strip_prefix("http://")?.rsplit_once(':')?;
    let fits = |c: u8| c.is_ascii_alphanumeric() || c == b'.' || c == b'-';
    let is_name = (1..=253).contains(&name.len()) && name.bytes().all(fits);
    let is_port = !port.starts_with(['0', '+']);
    let port = port.parse().ok().filter(|_| is_port)?;
    is_name.then_some((name, port))
}

/// What came out of copying with one machine.
pub struct Copied {
    /// In an order in which a log can take them.
    pub new: Vec<Arc<Entry>>,
    /// The last that it said about its changes.
    pub offer: Option<Offer>,
    pub end: Result<(), Problem>,
}

/// Copies both ways, until both have the same. `log` gets what is new.
pub async fn copy(me: &Me, log: &mut Log, peer: &str, addresses: &[String]) -> Copied {
    let mut copied = Copied {
        new: Vec::new(),
        offer: None,
        end: Err(Problem::Silent),
    };
    for address in addresses {
        match Line::open(address, peer).await {
            Ok(mut line) => {
                copied.end = talk(&mut line, me, log, None, &mut copied).await;
                break;
            }
            Err(problem) => copied.end = Err(problem),
        }
    }
    copied
}

/// `reply` is one that came already, for the request to join.
async fn talk(
    line: &mut Line,
    me: &Me,
    log: &mut Log,
    mut reply: Option<Reply>,
    copied: &mut Copied,
) -> Result<(), Problem> {
    let mut known = Numbers::new();
    let mut give: Vec<Signed> = Vec::new();
    // What this side takes no more of, and what the other one doesn't.
    let (mut full, mut full_there) = (BTreeSet::new(), BTreeSet::new());
    for _ in 0..MAX_ROUNDS {
        let reply = match reply.take() {
            Some(reply) => reply,
            None => {
                let challenge = line.challenge().await?;
                let request = Sync {
                    to: line.peer.clone(),
                    challenge,
                    nonce: nonce()?,
                    group: log.group.clone(),
                    offer: log.offer(&known),
                    full: full.clone(),
                    changes: give.clone(),
                };
                line.ask(me, SYNC, &request.nonce, &request, None).await?
            }
        };
        if let Some(name) = reply.removed_by {
            let own = log.removals_by(&me.id);
            if own == give {
                return Err(Problem::Removed(name));
            }
            // The other one may not know that this machine removed it first.
            give = own;
            continue;
        }
        let entries = read_all(reply.changes).await.map_err(|_| Problem::Wrong)?;
        let batch: Batch = log.take_all(entries);
        let moved = !batch.new.is_empty() || batch.known != known || !batch.full.is_subset(&full);
        known = batch.known;
        full.extend(batch.full);
        full_there.extend(reply.full);
        copied.new.extend(batch.new);
        // Someone could go on for ever with changes that replace each other.
        if !batch.dropped.is_empty() {
            copied.new.retain(|one| log.holds(one));
        }
        let (next, _) = log.missing(&reply.offer, &full_there, ROOM);
        copied.offer = Some(reply.offer);
        if next.is_empty() && !reply.more {
            return Ok(());
        }
        // The same again would go on for ever.
        if !moved && next == give {
            return Err(Problem::Stuck);
        }
        give = next;
    }
    Err(Problem::Stuck)
}

fn nonce() -> Result<String, Problem> {
    crate::random_hex::<16>().map_err(|_| Problem::Wrong)
}

/// Checks every signature, away from the async threads. One that is wrong is left out. Who passed
/// it on doesn't matter.
pub async fn read_all(changes: Vec<Signed>) -> Result<Vec<Arc<Entry>>> {
    let read = move || {
        let read = changes
            .into_iter()
            .filter_map(|one| Entry::read(one).ok().map(Arc::new));
        read.collect()
    };
    Ok(tokio::task::spawn_blocking(read).await?)
}

/// A way in to another server: the pass, when it ends, and the address of the one that gave it.
pub struct Way {
    pub pass: String,
    pub expires_at: i64,
    pub address: String,
}

/// Asks for a pass.
pub async fn pass(me: &Me, peer: &str, addresses: &[String]) -> Result<Option<Way>, Problem> {
    let mut last = Problem::Silent;
    for address in addresses {
        let mut line = match Line::open(address, peer).await {
            Ok(line) => line,
            Err(problem) => {
                last = problem;
                continue;
            }
        };
        let challenge = line.challenge().await?;
        let request = AskPass {
            to: peer.to_owned(),
            challenge,
            nonce: nonce()?,
        };
        let given: GivePass = line.ask(me, PASS, &request.nonce, &request, None).await?;
        // Only this address showed that it is the right server, so the pass may go nowhere else.
        return Ok(given
            .pass
            .zip(given.expires_at)
            .map(|(pass, expires_at)| Way {
                pass,
                expires_at,
                address: address.clone(),
            }));
    }
    Err(last)
}

/// Asks one thing over a link.
pub async fn ask_link(
    me: &Me,
    peer: &str,
    addresses: &[String],
    ask: Value,
) -> Result<Told, Problem> {
    let mut last = Problem::Silent;
    for address in addresses {
        let mut line = match Line::open(address, peer).await {
            Ok(line) => line,
            Err(problem) => {
                last = problem;
                continue;
            }
        };
        let request = AskLink {
            to: peer.to_owned(),
            challenge: line.challenge().await?,
            nonce: nonce()?,
            ask,
        };
        let told: TellLink = line.ask(me, LINK, &request.nonce, &request, None).await?;
        return match (told.ok, told.no) {
            (Some(answer), None) => Ok(Ok(answer)),
            (None, Some(words)) => Ok(Err(words)),
            _ => Err(Problem::Wrong),
        };
    }
    Err(last)
}

/// Uses an invitation. Gives the whole log of the group, and its changes in order.
pub async fn join(
    me: &Me,
    peer: &str,
    addresses: &[String],
    card: Card,
    secret: &str,
) -> Result<(Log, Vec<Arc<Entry>>), Problem> {
    let mut last = Problem::Silent;
    for address in addresses {
        let mut line = match Line::open(address, peer).await {
            Ok(line) => line,
            Err(problem) => {
                last = problem;
                continue;
            }
        };
        let challenge = line.challenge().await?;
        let request = Join {
            to: peer.to_owned(),
            from: me.id.clone(),
            challenge,
            nonce: nonce()?,
            name: card.name,
            addresses: card.addresses,
            client: card.client,
        };
        let reply: Reply = line
            .ask(me, JOIN, &request.nonce, &request, Some(secret))
            .await?;
        let mut log = Log::of(reply.group.clone());
        let mut copied = Copied {
            new: Vec::new(),
            offer: None,
            end: Ok(()),
        };
        talk(&mut line, me, &mut log, Some(reply), &mut copied).await?;
        if !log.is_member(&me.id) {
            return Err(Problem::Wrong);
        }
        return Ok((log, copied.new));
    }
    Err(last)
}

/// Whether this machine is there. It doesn't show its key for that.
pub async fn knock(address: &str, peer: &str) -> Result<(), Problem> {
    Line::open(address, peer).await.map(drop)
}

/// Shows that the sender of this body has the secret of an invitation.
pub fn proof_of(secret: &str, body: &str) -> Hmac<Sha256> {
    let mut proof = Hmac::new_from_slice(secret.as_bytes()).expect("a key can have any length");
    proof.update(b"ade-join-1\n");
    proof.update(body.as_bytes());
    proof
}

/// One connection to the door of a machine.
struct Line {
    sender: SendRequest<Full<Bytes>>,
    host: String,
    peer: String,
    /// One that came while connecting.
    challenge: Option<String>,
}

/// Something went wrong on the way, or nothing came in time.
fn silent<E>(_: E) -> Problem {
    Problem::Silent
}

impl Line {
    /// Connects, and looks who says to be there. Its signature comes with the first answer.
    async fn open(address: &str, peer: &str) -> Result<Self, Problem> {
        let (name, port) = parse_address(address).ok_or(Problem::Silent)?;
        let connect = async {
            let stream = TcpStream::connect((name, port)).await.map_err(silent)?;
            let _ = stream.set_nodelay(true);
            let connecting = hyper::client::conn::http1::handshake(TokioIo::new(stream));
            connecting.await.map_err(silent)
        };
        let (sender, connection) = timeout(PATIENCE, connect).await.map_err(silent)??;
        // It ends when the sender is gone.
        tokio::spawn(connection);
        let mut line = Self {
            sender,
            host: format!("{name}:{port}"),
            peer: peer.to_owned(),
            challenge: None,
        };
        let challenge = line.ask_challenge().await?;
        line.challenge = Some(challenge);
        Ok(line)
    }

    async fn challenge(&mut self) -> Result<String, Problem> {
        match self.challenge.take() {
            Some(challenge) => Ok(challenge),
            None => self.ask_challenge().await,
        }
    }

    async fn ask_challenge(&mut self) -> Result<String, Problem> {
        let (_, body) = self
            .post("/machine/challenge", HeaderMap::new(), Bytes::new(), 4096)
            .await?;
        let given: Challenge = serde_json::from_slice(&body).map_err(|_| Problem::Another)?;
        if given.machine == self.peer {
            Ok(given.challenge)
        } else {
            Err(Problem::Another)
        }
    }

    /// Signs a request, and checks that the answer is from the right machine and for this request.
    async fn ask<T: DeserializeOwned>(
        &mut self,
        me: &Me,
        path: &str,
        nonce: &str,
        request: &impl Serialize,
        secret: Option<&str>,
    ) -> Result<T, Problem> {
        let body = serde_json::to_string(request).map_err(|_| Problem::Wrong)?;
        let proof = secret.map(|secret| hex(&proof_of(secret, &body).finalize().into_bytes()));
        let signed = sign(&me.key, &request_to(path), body);
        let mut headers = HeaderMap::new();
        let given = [
            (MACHINE, Some(&me.id)),
            (SIGNATURE, Some(&signed.signature)),
            (PROOF, proof.as_ref()),
        ];
        for (name, value) in given {
            if let Some(value) = value {
                headers.insert(name, value.parse().map_err(|_| Problem::Wrong)?);
            }
        }
        let (headers, body) = self
            .post(path, headers, signed.body.into(), MAX_BODY)
            .await?;
        let read = || -> Result<T> {
            let body = String::from_utf8(body.to_vec())?;
            let signature = headers.get(SIGNATURE).context("no signature")?;
            let signature = signature.to_str()?.to_owned();
            let signed = Signed { body, signature };
            verify(&self.peer, ANSWER, &signed)?;
            let meant: Meant = serde_json::from_str(&signed.body)?;
            ensure!(meant.to == me.id && meant.nonce == nonce);
            Ok(serde_json::from_str(&signed.body)?)
        };
        read().map_err(|_| Problem::Wrong)
    }

    async fn post(
        &mut self,
        path: &str,
        headers: HeaderMap,
        body: Bytes,
        most: usize,
    ) -> Result<(HeaderMap, Bytes), Problem> {
        let request = Request::post(path)
            .header("host", &self.host)
            .header("content-type", "application/json");
        let mut request = request.body(Full::new(body)).map_err(|_| Problem::Silent)?;
        request.headers_mut().extend(headers);
        let answer = async {
            let answer = self.sender.send_request(request).await.map_err(silent)?;
            let (head, body) = answer.into_parts();
            let body: Incoming = body;
            let body = Limited::new(body, most).collect().await;
            Ok::<_, Problem>((head, body.map_err(|_| Problem::Wrong)?.to_bytes()))
        };
        let (head, body) = timeout(PATIENCE, answer).await.map_err(silent)??;
        match head.status {
            StatusCode::OK => Ok((head.headers, body)),
            StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => Err(Problem::Refused),
            StatusCode::NOT_FOUND => Err(Problem::Another),
            _ => Err(Problem::Wrong),
        }
    }
}

/// The name in what was said about a machine. It can't be trusted to fit.
pub fn name_in(said: &Entry) -> Option<String> {
    #[derive(Deserialize)]
    struct Name {
        name: String,
    }
    let card: Name = serde_json::from_str(said.change.content.get()).ok()?;
    crate::phones::clean_name(&card.name).ok()
}

/// The name and the addresses of a machine. Nothing here can be trusted to fit.
pub fn card(log: &Log, machine: &str) -> (String, Vec<String>) {
    #[derive(Deserialize)]
    struct Addresses {
        addresses: Vec<String>,
    }
    let (named, placed) = log.about(machine);
    let name = named.and_then(|one| name_in(&one));
    let placed =
        placed.and_then(|one| serde_json::from_str::<Addresses>(one.change.content.get()).ok());
    let addresses = placed.into_iter().flat_map(|card| card.addresses);
    let addresses = addresses.filter(|address| parse_address(address).is_some());
    (
        name.unwrap_or_else(|| "A computer without a name".to_owned()),
        addresses.take(MAX_ADDRESSES).collect(),
    )
}

/// Whether it only controls other computers. Only the machine itself says so, like its addresses.
pub fn is_client(log: &Log, machine: &str) -> bool {
    #[derive(Deserialize)]
    struct Role {
        #[serde(default)]
        client: bool,
    }
    let placed = log.about(machine).1;
    let role = placed.and_then(|one| serde_json::from_str::<Role>(one.change.content.get()).ok());
    role.is_some_and(|role| role.client)
}

pub const MAX_ADDRESSES: usize = 8;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_should_be_plain_http_with_a_port() {
        assert_eq!(
            parse_address("http://mac-mini:4000"),
            Some(("mac-mini", 4000))
        );
        assert_eq!(parse_address("http://127.0.0.1:1"), Some(("127.0.0.1", 1)));
        for bad in [
            "https://mac-mini:4000",
            "http://mac-mini",
            "http://mac-mini:0",
            "http://mac-mini:04",
            "http://mac-mini:70000",
            "http://me@mac-mini:4000",
            "http://mac-mini:4000/x",
            "http://a b:1",
            "http://:1",
        ] {
            assert_eq!(parse_address(bad), None, "{bad}");
        }
    }
}
