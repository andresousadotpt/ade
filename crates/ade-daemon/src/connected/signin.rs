//! Signing in to an app with the browser: OAuth as the standard of 2026-07-28 says. Who is asked,
//! with what name, and how tokens come and are renewed.

use axum::http::header::AUTHORIZATION;
use axum::http::{HeaderValue, StatusCode};
use base64::Engine;
use base64::prelude::{BASE64_STANDARD, BASE64_URL_SAFE_NO_PAD};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;
use zeroize::{Zeroize, Zeroizing};

use super::wire::{self, Address, Out, PATIENCE, Reach, within};
use super::{Challenge, Problem};
use crate::secret::Secret;
use crate::store::now_ms;

const MAX_SCOPE: usize = 2_000;
const MAX_TOKEN: usize = 16 * 1024;
/// So long before its end, a token counts as ended.
const EARLY_MS: i64 = 60 * 1000;

/// Where one signs in, and what it can do.
pub struct Server {
    /// Exactly as it says it.
    pub issuer: String,
    authorize: Address,
    token: Address,
    register: Option<Address>,
    /// It takes the secret of a client in a header.
    takes_header: bool,
    /// It promised to say who it is when it answers.
    says_issuer: bool,
    reach: Reach,
    scopes: Vec<String>,
}

/// What an app says about its sign-in.
pub struct Wanted {
    pub server: Server,
    /// The address that a token is for.
    resource: String,
    scope: Option<String>,
}

/// ADE's name at one sign-in server.
pub struct Client {
    pub id: String,
    pub secret: Option<Secret>,
    /// The user typed it.
    pub typed: bool,
}

/// What belongs to a sign-in. It is saved only in the sealed text of its account.
pub struct Tokens {
    pub issuer: String,
    /// Where tokens are renewed.
    pub server: String,
    pub takes_header: bool,
    /// The address was given by someone on the internet.
    pub public: bool,
    pub client: Client,
    pub resource: String,
    pub scope: Option<String>,
    pub access: Secret,
    pub refresh: Option<Secret>,
    pub ends_at: Option<i64>,
}

/// A sign-in that waits for the browser.
pub struct Started {
    wanted: Wanted,
    client: Client,
    /// Where the browser comes back to.
    back: String,
    state: String,
    verifier: Secret,
}

/// Percent-encodes everything that isn't surely safe.
fn encoded(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

fn form(fields: &[(&str, &str)]) -> Zeroizing<String> {
    let mut text = Zeroizing::new(String::with_capacity(4 * MAX_TOKEN));
    for (name, value) in fields {
        if !text.is_empty() {
            text.push('&');
        }
        text.push_str(name);
        text.push('=');
        let mut value = encoded(value);
        text.push_str(&value);
        value.zeroize();
    }
    text
}

async fn get(address: &Address, reach: Reach) -> Result<Option<Value>, Problem> {
    within(PATIENCE, async {
        let head = wire::send(Out::get(address, reach)).await?;
        match head.status {
            StatusCode::OK => head.json().await.map(Some),
            status if status.is_server_error() => Err(Problem::Broken),
            _ => Ok(None),
        }
    })
    .await
}

/// An address that someone else gave. Without encryption only when the app itself is on this
/// computer, too.
fn given(text: &str, app: &Address) -> Result<Address, Problem> {
    let address = Address::read(text).map_err(|_| Problem::Strange)?;
    if address.is_here() && !app.is_here() {
        return Err(Problem::Strange);
    }
    Ok(address)
}

/// Finds out where one signs in for this app.
pub async fn find(app: &Address, asks: &Challenge) -> Result<Wanted, Problem> {
    let reach = if asks.is_public {
        Reach::Public
    } else {
        Reach::Any
    };
    let mut about = None;
    match &asks.metadata {
        Some(text) => about = get(&given(text, app)?, reach).await?,
        None => {
            let path = app.path().trim_end_matches('/');
            let start = "/.well-known/oauth-protected-resource";
            for path in [format!("{start}{path}"), start.to_owned()] {
                about = get(&app.at(&path)?, reach).await?;
                if about.is_some() {
                    break;
                }
            }
        }
    }
    let (resource, issuer, scopes) = match &about {
        Some(about) => {
            let resource = about["resource"].as_str().ok_or(Problem::Strange)?;
            if !covers(resource, app) {
                return Err(Problem::Strange);
            }
            let issuer = about["authorization_servers"][0].as_str();
            let issuer = issuer.ok_or(Problem::Strange)?;
            (
                resource.to_owned(),
                issuer.to_owned(),
                words(&about["scopes_supported"]),
            )
        }
        // The first versions of the standard had no such description. The app is then its own
        // sign-in server.
        None => (app.without_query(), app.origin(), Vec::new()),
    };
    let server = describe(&issuer, app, reach).await?;
    let server = server.ok_or(if about.is_some() {
        Problem::Strange
    } else {
        Problem::NoSignIn
    })?;
    let mut scope = asks.scope.clone().unwrap_or_else(|| scopes.join(" "));
    // Without this, many give no refresh token.
    let offline = "offline_access";
    if server.scopes.iter().any(|known| known == offline)
        && !scope.split(' ').any(|known| known == offline)
    {
        scope = format!("{scope} {offline}");
    }
    let scope = scope.trim().to_owned();
    if !scope.is_empty() && !is_scope(&scope) {
        return Err(Problem::Strange);
    }
    Ok(Wanted {
        server,
        resource,
        scope: (!scope.is_empty()).then_some(scope),
    })
}

impl Wanted {
    /// Asks for these rights, too.
    pub fn add_scopes(&mut self, more: &[String]) {
        let mut all: Vec<&str> = Vec::new();
        let texts = self.scope.iter().chain(more);
        for scope in texts.flat_map(|text| text.split_whitespace()) {
            if !all.contains(&scope) {
                all.push(scope);
            }
        }
        let all = all.join(" ");
        if !all.is_empty() && all.len() <= MAX_SCOPE {
            self.scope = Some(all);
        }
    }
}

/// The names of rights, and nothing else.
pub fn is_scope(text: &str) -> bool {
    let fits = |byte: u8| (b' '..=b'~').contains(&byte) && byte != b'"' && byte != b'\\';
    !text.is_empty() && text.len() <= MAX_SCOPE && text.bytes().all(fits)
}

fn words(list: &Value) -> Vec<String> {
    let all = list.as_array().into_iter().flatten();
    all.filter_map(Value::as_str).map(str::to_owned).collect()
}

/// Whether a description for this address also counts for the app.
fn covers(resource: &str, app: &Address) -> bool {
    let Ok(resource) = Address::read(resource) else {
        return false;
    };
    let path = resource.path().trim_end_matches('/');
    let rest = app.path().strip_prefix(path);
    resource.origin() == app.origin()
        && resource
            .query()
            .is_none_or(|query| app.query() == Some(query))
        && rest.is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

/// The description of a sign-in server. Nothing when there is none.
async fn describe(issuer: &str, app: &Address, reach: Reach) -> Result<Option<Server>, Problem> {
    let place = given(issuer, app)?;
    if place.query().is_some() {
        return Err(Problem::Strange);
    }
    let path = place.path().trim_end_matches('/');
    let mut places = vec![
        format!("/.well-known/oauth-authorization-server{path}"),
        format!("/.well-known/openid-configuration{path}"),
    ];
    if !path.is_empty() {
        places.push(format!("{path}/.well-known/openid-configuration"));
    }
    for path in places {
        let Some(about) = get(&place.at(&path)?, reach).await? else {
            continue;
        };
        // One server can't speak for another one.
        if about["issuer"] != issuer {
            return Err(Problem::Strange);
        }
        if !words(&about["code_challenge_methods_supported"])
            .iter()
            .any(|way| way == "S256")
        {
            return Err(Problem::Strange);
        }
        let address = |name: &str| match about[name].as_str() {
            Some(text) => given(text, app).map(Some),
            None => Ok(None),
        };
        let ways = words(&about["token_endpoint_auth_methods_supported"]);
        return Ok(Some(Server {
            issuer: issuer.to_owned(),
            authorize: address("authorization_endpoint")?.ok_or(Problem::Strange)?,
            token: address("token_endpoint")?.ok_or(Problem::Strange)?,
            register: address("registration_endpoint")?,
            takes_header: ways.is_empty() || ways.iter().any(|way| way == "client_secret_basic"),
            says_issuer: about["authorization_response_iss_parameter_supported"] == true,
            reach,
            scopes: words(&about["scopes_supported"]),
        }));
    }
    Ok(None)
}

impl Server {
    /// Who gets the sign-in in the end, for the user. The page that opens can be at another place,
    /// and the app chooses both.
    pub fn gets(&self) -> String {
        self.token.place().to_owned()
    }

    /// ADE makes itself known there. Nothing when that is not possible.
    async fn meet(&self, back: &str) -> Result<Option<Client>, Problem> {
        let Some(address) = &self.register else {
            return Ok(None);
        };
        let about = json!({
            "client_name": "ADE",
            "redirect_uris": [back],
            "grant_types": ["authorization_code", "refresh_token"],
            "response_types": ["code"],
            "token_endpoint_auth_method": "none",
            "application_type": "native",
        });
        let body = about.to_string().into_bytes();
        let answer = within(PATIENCE, async {
            let out = Out::post(address, self.reach, "application/json", body);
            let head = wire::send(out).await?;
            if head.status.is_server_error() {
                return Err(Problem::Broken);
            }
            if !head.status.is_success() {
                return Ok(None);
            }
            head.json().await.map(Some)
        })
        .await?;
        let Some(mut answer) = answer else {
            return Ok(None);
        };
        let id = answer["client_id"].as_str().ok_or(Problem::Strange)?;
        let id = id.to_owned();
        let secret = match answer["client_secret"].take() {
            Value::String(secret) => Some(Secret::new(secret)),
            _ => None,
        };
        check_client(&id, secret.as_ref()).map_err(|_| Problem::Strange)?;
        Ok(Some(Client {
            id,
            secret,
            typed: false,
        }))
    }
}

/// The error is for the user.
pub fn check_client(id: &str, secret: Option<&Secret>) -> Result<(), String> {
    let fits = |text: &str, max: usize| {
        !text.is_empty()
            && text.len() <= max
            && text.bytes().all(|byte| (b' '..=b'~').contains(&byte))
    };
    if !fits(id, 2_000) || !secret.is_none_or(|secret| fits(secret.reveal(), MAX_TOKEN)) {
        return Err("This is no client id, or no client secret".to_owned());
    }
    Ok(())
}

/// Begins a sign-in. Gives the address for the browser with it.
pub async fn start(
    wanted: Wanted,
    client: Option<Client>,
    back: String,
) -> Result<(Started, String), Problem> {
    let client = match client {
        Some(client) => client,
        None => { wanted.server.meet(&back).await? }
            .ok_or_else(|| Problem::ClientId(wanted.server.gets()))?,
    };
    let random = || crate::random_hex::<32>().map_err(|_| Problem::Strange);
    let (state, verifier) = (random()?, Secret::new(random()?));
    let proof = BASE64_URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.reveal()));
    let mut fields = vec![
        ("response_type", "code"),
        ("client_id", client.id.as_str()),
        ("redirect_uri", back.as_str()),
        ("state", state.as_str()),
        ("code_challenge", proof.as_str()),
        ("code_challenge_method", "S256"),
        ("resource", wanted.resource.as_str()),
    ];
    if let Some(scope) = &wanted.scope {
        fields.push(("scope", scope));
        if scope.split(' ').any(|scope| scope == "offline_access") {
            fields.push(("prompt", "consent"));
        }
    }
    let authorize = &wanted.server.authorize;
    let joined = if authorize.query().is_some() {
        '&'
    } else {
        '?'
    };
    let url = format!("{authorize}{joined}{}", *form(&fields));
    let started = Started {
        client,
        back,
        state,
        verifier,
        wanted,
    };
    Ok((started, url))
}

/// What the browser brought.
pub struct Brought {
    pub state: String,
    pub code: Secret,
    pub issuer: Option<String>,
}

impl Started {
    pub fn state(&self) -> &str {
        &self.state
    }

    /// Whether the browser comes from the right sign-in, and from the right server.
    pub fn fits(&self, state: &str, issuer: Option<&str>) -> bool {
        let server = &self.wanted.server;
        let same_server = match issuer {
            Some(issuer) => issuer == server.issuer,
            None => !server.says_issuer,
        };
        same_server && bool::from(self.state.as_bytes().ct_eq(state.as_bytes()))
    }

    /// Changes the code for tokens.
    pub async fn finish(self, brought: Brought) -> Result<Tokens, Problem> {
        if !self.fits(&brought.state, brought.issuer.as_deref()) {
            return Err(Problem::Strange);
        }
        let server = self.wanted.server;
        let fields = [
            ("grant_type", "authorization_code"),
            ("code", brought.code.reveal()),
            ("redirect_uri", &self.back),
            ("code_verifier", self.verifier.reveal()),
            ("resource", &self.wanted.resource),
        ];
        let got = ask(
            &server.token,
            server.reach,
            &self.client,
            server.takes_header,
            &fields,
        )
        .await?;
        Ok(Tokens {
            issuer: server.issuer,
            server: server.token.to_string(),
            takes_header: server.takes_header,
            public: server.reach == Reach::Public,
            client: self.client,
            resource: self.wanted.resource,
            scope: got.scope.or(self.wanted.scope),
            access: got.access,
            refresh: got.refresh,
            ends_at: got.ends_at,
        })
    }
}

impl Tokens {
    pub fn is_old(&self) -> bool {
        self.ends_at
            .is_some_and(|ends_at| ends_at - EARLY_MS <= now_ms())
    }

    /// New ones for these. `Ended` when there can be none.
    pub async fn renew(&mut self) -> Result<(), Problem> {
        let refresh = self.refresh.as_ref().ok_or(Problem::Ended)?;
        let server = Address::read(&self.server).map_err(|_| Problem::Strange)?;
        let reach = if self.public {
            Reach::Public
        } else {
            Reach::Any
        };
        let fields = [
            ("grant_type", "refresh_token"),
            ("refresh_token", refresh.reveal()),
            ("resource", &self.resource),
        ];
        let got = ask(&server, reach, &self.client, self.takes_header, &fields).await?;
        self.access = got.access;
        self.ends_at = got.ends_at;
        // Many give a new one each time, and the old one is then worth nothing.
        if got.refresh.is_some() {
            self.refresh = got.refresh;
        }
        if got.scope.is_some() {
            self.scope = got.scope;
        }
        Ok(())
    }
}

struct Got {
    access: Secret,
    refresh: Option<Secret>,
    ends_at: Option<i64>,
    scope: Option<String>,
}

/// Asks for tokens.
async fn ask(
    server: &Address,
    reach: Reach,
    client: &Client,
    takes_header: bool,
    fields: &[(&str, &str)],
) -> Result<Got, Problem> {
    let mut fields = fields.to_vec();
    let mut header = None;
    match &client.secret {
        Some(secret) if takes_header => {
            let pair = Zeroizing::new(format!(
                "{}:{}",
                encoded(&client.id),
                encoded(secret.reveal())
            ));
            let text = Zeroizing::new(format!("Basic {}", BASE64_STANDARD.encode(&*pair)));
            let mut value = HeaderValue::from_str(&text).map_err(|_| Problem::Strange)?;
            value.set_sensitive(true);
            header = Some(value);
        }
        Some(secret) => {
            fields.push(("client_id", &client.id));
            fields.push(("client_secret", secret.reveal()));
        }
        None => fields.push(("client_id", &client.id)),
    }
    let body = form(&fields).as_bytes().to_vec();
    let mut out = Out::post(server, reach, "application/x-www-form-urlencoded", body);
    if let Some(header) = header {
        out.headers.insert(AUTHORIZATION, header);
    }
    let (status, answer) = within(PATIENCE, async {
        let head = wire::send(out).await?;
        let status = head.status;
        if status.is_server_error() {
            return Err(Problem::Broken);
        }
        if status == StatusCode::TOO_MANY_REQUESTS {
            return Err(Problem::Busy);
        }
        Ok((status, head.json().await))
    })
    .await?;
    if !status.is_success() {
        let over = ["invalid_grant", "invalid_client", "unauthorized_client"];
        let error = answer.ok();
        let error = error.as_ref().and_then(|answer| answer["error"].as_str());
        return Err(match error {
            Some(error) if over.contains(&error) => Problem::Ended,
            _ => Problem::Strange,
        });
    }
    let mut answer = answer?;
    let bearer = answer["token_type"].as_str();
    if !bearer.is_some_and(|kind| kind.eq_ignore_ascii_case("bearer")) {
        return Err(Problem::Strange);
    }
    let mut token = |name: &str| match answer[name].take() {
        Value::String(token) => Some(Secret::new(token)),
        _ => None,
    };
    let (access, refresh) = (token("access_token"), token("refresh_token"));
    let access = access.ok_or(Problem::Strange)?;
    for token in [Some(&access), refresh.as_ref()].into_iter().flatten() {
        let text = token.reveal();
        let fits = text.bytes().all(|byte| byte.is_ascii_graphic());
        if text.is_empty() || text.len() > MAX_TOKEN || !fits {
            return Err(Problem::Strange);
        }
    }
    // Some send it as text.
    let seconds = &answer["expires_in"];
    let seconds = seconds
        .as_i64()
        .or_else(|| seconds.as_str()?.parse().ok())
        .filter(|seconds| *seconds > 0);
    let scope = answer["scope"].as_str();
    Ok(Got {
        access,
        refresh,
        ends_at: seconds.map(|seconds| now_ms().saturating_add(seconds.saturating_mul(1000))),
        scope: scope
            .filter(|scope| !scope.is_empty() && scope.len() <= MAX_SCOPE)
            .map(str::to_owned),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_description_should_count_only_for_its_own_address() {
        let app = Address::read("https://mcp.example.com/team/mcp").unwrap();
        for good in [
            "https://mcp.example.com/team/mcp",
            "https://mcp.example.com/team/",
            "https://mcp.example.com/team",
            "https://MCP.example.com",
        ] {
            assert!(covers(good, &app), "{good}");
        }
        for bad in [
            "https://mcp.example.com/te",
            "https://mcp.example.com/team/mcp/x",
            "https://example.com/team/mcp",
            "https://mcp.example.com:8443/team/mcp",
            "https://mcp.example.com.evil.example/team/mcp",
            "http://mcp.example.com/team/mcp",
            "https://mcp.example.com/team/mcp?a=b",
            "",
        ] {
            assert!(!covers(bad, &app), "{bad}");
        }
    }

    #[test]
    fn nobody_on_the_internet_should_send_ade_to_this_computer() {
        let far = Address::read("https://mcp.example.com/mcp").unwrap();
        let here = Address::read("http://127.0.0.1:3000/mcp").unwrap();
        for text in [
            "http://127.0.0.1:80/",
            "https://localhost/",
            "https://[::1]/",
        ] {
            assert!(given(text, &far).is_err(), "{text}");
            assert!(given(text, &here).is_ok(), "{text}");
        }
        assert!(given("http://login.example.com/", &here).is_err());
    }

    #[test]
    fn a_form_should_keep_its_fields_apart() {
        let text = form(&[("a", "x&b=y"), ("c", "ä +/=")]);
        assert_eq!(&*text, "a=x%26b%3Dy&c=%C3%A4%20%2B%2F%3D");
    }
}
