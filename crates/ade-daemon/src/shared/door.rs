//! The port for other machines: three requests, and its own checks. Nothing from the desktop's port
//! is here. Everybody who can reach it may ask for a challenge. Everything else needs the signature
//! of a machine of the group, or an invitation. The requests of apps with a pass are beside these, in
//! `http`.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::body::Body;
use axum::extract::{Extension, Request, State};
use axum::http::header::{CONTENT_TYPE, ORIGIN};
use axum::http::{HeaderMap, StatusCode};
use axum::middleware::{Next, from_fn};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use hmac::{Hmac, KeyInit, Mac};
use serde::Serialize;
use serde::de::DeserializeOwned;
use sha2::Sha256;

use super::change::{ANSWER, MAX_MACHINES, Signed, request_to, sign, verify};
use super::link::{
    self, AskLink, AskPass, Challenge, GivePass, Join, Me, Reply, Sync, TellLink, Told,
};
use super::{Shared, Stranger};
use crate::agents::lock;
use crate::http::{Failure, refuse};
use crate::lines::Line;
use crate::{hex, unhex};

/// How long a connection may stay open after a request.
const REQUEST_TIME: Duration = Duration::from_secs(30);
/// How long a challenge can be used.
const CHALLENGE_TIME: Duration = Duration::from_secs(60);
const MAX_JOIN: usize = 16 * 1024;

pub fn router(shared: &Arc<Shared>) -> Router {
    Router::new()
        .route("/machine/challenge", post(challenge))
        .route(link::SYNC, post(sync))
        .route(link::JOIN, post(join))
        .route(link::PASS, post(pass))
        .route_layer(from_fn(guard))
        .with_state(Arc::clone(shared))
}

/// The name in `Host` is the one that the other machine uses, so it can be anything. But each `POST`
/// of a browser has an `Origin`, and no web page has business here.
pub async fn guard(
    Extension(line): Extension<Arc<Line>>,
    request: Request,
    next: Next,
) -> Response {
    line.give(REQUEST_TIME);
    line.trust(None);
    if request.headers().contains_key(ORIGIN) {
        return refuse(StatusCode::FORBIDDEN, "wrong origin");
    }
    next.run(request).await
}

/// Texts that one machine has to sign, each one once. They hold their own time and a proof that
/// they are from here, so nobody can fill a list with them.
pub struct Challenges {
    key: [u8; 32],
    start: Instant,
    used: Mutex<BTreeMap<String, u64>>,
}

impl Challenges {
    pub fn new() -> anyhow::Result<Self> {
        let key = crate::random_hex::<32>()?;
        Ok(Self {
            key: unhex(&key).expect("it was just written like this"),
            start: Instant::now(),
            used: Mutex::default(),
        })
    }

    fn now(&self) -> u64 {
        u64::try_from(self.start.elapsed().as_millis()).unwrap_or(u64::MAX)
    }

    fn mac(&self, text: &str) -> Hmac<Sha256> {
        let mut mac = Hmac::new_from_slice(&self.key).expect("a key can have any length");
        mac.update(text.as_bytes());
        mac
    }

    fn make(&self) -> anyhow::Result<String> {
        let text = format!("{}.{}", self.now(), crate::random_hex::<16>()?);
        let mac = hex(&self.mac(&text).finalize().into_bytes());
        Ok(format!("{text}.{mac}"))
    }

    /// Whether this is one from here that can still be used. From now on, it can't.
    fn use_up(&self, challenge: &str) -> bool {
        let Some((text, mac)) = challenge.rsplit_once('.') else {
            return false;
        };
        let right = unhex::<32>(mac).is_some_and(|mac| self.mac(text).verify_slice(&mac).is_ok());
        let made = text.split_once('.').and_then(|(made, _)| made.parse().ok());
        let Some(made) = made.filter(|_: &u64| right) else {
            return false;
        };
        let now = self.now();
        let time = CHALLENGE_TIME.as_millis() as u64;
        let mut used = lock(&self.used);
        used.retain(|_, made| now - *made < time);
        now - made < time && used.insert(challenge.to_owned(), made).is_none()
    }
}

async fn challenge(State(shared): State<Arc<Shared>>) -> Result<Json<Challenge>, Failure> {
    Ok(Json(Challenge {
        machine: shared.me().await?.id,
        challenge: shared.challenges.make()?,
    }))
}

fn forbidden() -> Failure {
    let message = "this machine is not in the group".to_owned();
    Failure(StatusCode::FORBIDDEN, message)
}

/// Who says to have sent this.
fn sender(headers: &HeaderMap) -> Result<String, Failure> {
    let sender = headers.get(link::MACHINE).and_then(|id| id.to_str().ok());
    sender.map(str::to_owned).ok_or_else(forbidden)
}

/// The body, after its signature was checked, and before anything in it was read.
async fn body_of(
    path: &str,
    from: &str,
    headers: &HeaderMap,
    body: Body,
    most: usize,
) -> Result<String, Failure> {
    let bad = || Failure(StatusCode::BAD_REQUEST, "this cannot be read".to_owned());
    let body = axum::body::to_bytes(body, most).await.map_err(|_| bad())?;
    let signature = headers.get(link::SIGNATURE).and_then(|s| s.to_str().ok());
    let signed = Signed {
        body: String::from_utf8(body.into()).map_err(|_| bad())?,
        signature: signature.ok_or_else(forbidden)?.to_owned(),
    };
    verify(from, &request_to(path), &signed).map_err(|_| forbidden())?;
    Ok(signed.body)
}

fn read<T: DeserializeOwned>(body: &str) -> Result<T, Failure> {
    let bad = |_| Failure(StatusCode::BAD_REQUEST, "this cannot be read".to_owned());
    serde_json::from_str(body).map_err(bad)
}

impl Shared {
    /// Whether the one that signed this meant this machine, and did it now.
    pub(super) fn is_for(&self, me: &Me, to: &str, challenge: &str) -> Result<(), Failure> {
        if to == me.id && self.challenges.use_up(challenge) {
            Ok(())
        } else {
            let message = "this challenge cannot be used".to_owned();
            Err(Failure(StatusCode::UNAUTHORIZED, message))
        }
    }
}

/// Signs an answer for the one that asked.
fn answer(me: &Me, reply: &impl Serialize) -> Result<Response, Failure> {
    let body = serde_json::to_string(reply).map_err(anyhow::Error::from)?;
    let signed = sign(&me.key, ANSWER, body);
    let headers = [
        (CONTENT_TYPE.as_str(), "application/json"),
        (link::SIGNATURE, &signed.signature),
    ];
    Ok((headers, signed.body).into_response())
}

async fn sync(
    State(shared): State<Arc<Shared>>,
    Extension(line): Extension<Arc<Line>>,
    headers: HeaderMap,
    body: Body,
) -> Result<Response, Failure> {
    let from = sender(&headers)?;
    // Before a large body is read.
    let is_in = shared.is_in(&from).await?.ok_or_else(forbidden)?;
    let body = body_of(link::SYNC, &from, &headers, body, link::MAX_BODY).await?;
    let me = shared.me().await?;
    let mut request: Sync = read(&body)?;
    shared.is_for(&me, &request.to, &request.challenge)?;
    let mut changes = std::mem::take(&mut request.changes);
    if !is_in {
        // It has little to say, see `Log::accused_by`.
        changes.truncate(MAX_MACHINES);
    }
    let changes = link::read_all(changes).await?;
    let reply = shared.give_and_take(&me, &from, &request, changes).await?;
    let reply = reply.map_err(|Stranger| forbidden())?;
    line.trust(reply.removed_by.is_none().then_some(&from));
    let reply = Reply {
        to: from,
        nonce: request.nonce,
        ..reply
    };
    answer(&me, &reply)
}

async fn join(
    State(shared): State<Arc<Shared>>,
    Extension(line): Extension<Arc<Line>>,
    headers: HeaderMap,
    body: Body,
) -> Result<Response, Failure> {
    let from = sender(&headers)?;
    let body = body_of(link::JOIN, &from, &headers, body, MAX_JOIN).await?;
    let proof = headers.get(link::PROOF).and_then(|p| p.to_str().ok());
    let proof: Option<[u8; 32]> = proof.and_then(unhex);
    let me = shared.me().await?;
    let request: Join = read(&body)?;
    let proof = proof
        .filter(|_| request.from == from)
        .ok_or_else(forbidden)?;
    let reply = shared.let_in(&me, &from, &body, &proof, &request).await?;
    line.trust(Some(&from));
    let reply = Reply {
        to: from,
        nonce: request.nonce,
        ..reply
    };
    answer(&me, &reply)
}

async fn pass(
    State(shared): State<Arc<Shared>>,
    Extension(line): Extension<Arc<Line>>,
    headers: HeaderMap,
    body: Body,
) -> Result<Response, Failure> {
    let from = sender(&headers)?;
    if shared.is_in(&from).await? != Some(true) {
        return Err(forbidden());
    }
    let body = body_of(link::PASS, &from, &headers, body, MAX_JOIN).await?;
    let me = shared.me().await?;
    let request: AskPass = read(&body)?;
    shared.is_for(&me, &request.to, &request.challenge)?;
    let (pass, expires_at) = shared.give_pass(&from).await?.unzip();
    line.trust(Some(&from));
    let given = GivePass {
        to: from,
        nonce: request.nonce,
        pass,
        expires_at,
    };
    answer(&me, &given)
}

/// A question of an agent on another machine, and everything that the answer needs.
pub struct Asked {
    me: Me,
    pub from: String,
    nonce: String,
    pub ask: serde_json::Value,
}

/// Reads a question that came over a link. What it may do is not looked at here.
pub async fn read_link(
    shared: &Shared,
    line: &Line,
    headers: &HeaderMap,
    body: Body,
) -> Result<Asked, Failure> {
    let from = sender(headers)?;
    if !shared.state().await?.can_come_in(&from) {
        return Err(forbidden());
    }
    let body = body_of(link::LINK, &from, headers, body, link::MAX_BODY).await?;
    let me = shared.me().await?;
    let request: AskLink = read(&body)?;
    shared.is_for(&me, &request.to, &request.challenge)?;
    line.trust(Some(&from));
    Ok(Asked {
        me,
        from,
        nonce: request.nonce,
        ask: request.ask,
    })
}

impl Asked {
    pub fn answer(self, told: Told) -> Result<Response, Failure> {
        let (ok, no) = match told {
            Ok(answer) => (Some(answer), None),
            Err(words) => (None, Some(words)),
        };
        let told = TellLink {
            to: self.from,
            nonce: self.nonce,
            ok,
            no,
        };
        answer(&self.me, &told)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_challenge_should_work_once_and_not_for_ever() {
        let challenges = Challenges::new().unwrap();
        let one = challenges.make().unwrap();
        assert!(challenges.use_up(&one));
        assert!(!challenges.use_up(&one));
        // From another start, or changed.
        assert!(!challenges.use_up(&Challenges::new().unwrap().make().unwrap()));
        let other = challenges.make().unwrap();
        assert!(!challenges.use_up(&format!("1{other}")));
        for wrong in ["", ".", "1.2", "1.2.3"] {
            assert!(!challenges.use_up(wrong));
        }
        let now = Instant::now();
        let old = Challenges {
            key: challenges.key,
            start: now.checked_sub(Duration::from_secs(61)).unwrap(),
            used: Mutex::default(),
        };
        // Made at the start of that one, and so 61 seconds ago.
        let first = Challenges {
            key: challenges.key,
            start: now,
            used: Mutex::default(),
        };
        assert!(!old.use_up(&first.make().unwrap()));
    }
}
