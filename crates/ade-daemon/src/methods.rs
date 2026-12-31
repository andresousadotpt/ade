//! What an agent says about signing in: its methods, its accounts and its links. All of it is
//! checked here before a user sees it, and before anything runs.

use std::collections::{BTreeMap, HashSet};

use axum::http::Uri;
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;

use crate::describe::{visible_line, visible_text};
use crate::process::Program;

const MAX_METHODS: usize = 50;
const MAX_ACCOUNTS: usize = 20;
const MAX_ID: usize = 1_000;
const MAX_NAME: usize = 200;
const MAX_DESCRIPTION: usize = 2_000;
/// A command that is longer than this cannot be checked by a person.
const MAX_COMMAND: usize = 8 * 1024;
const MAX_ADDRESS: usize = 8 * 1024;

/// Variables that change which code a program loads, which programs it runs, which settings it
/// reads, or where it connects. In capital letters, because some programs ignore the difference.
const REFUSED_NAMES: &[&str] = &[
    "ALL_PROXY",
    "BASH_ENV",
    "BROWSER",
    "CDPATH",
    "CLASSPATH",
    "EDITOR",
    "ENV",
    "GCONV_PATH",
    "GODEBUG",
    "HOME",
    "HOSTALIASES",
    "IFS",
    "LOCALDOMAIN",
    "LOCPATH",
    "NLSPATH",
    "PAGER",
    "PATH",
    "PHPRC",
    "PROMPT_COMMAND",
    "PS4",
    "RESOLV_HOST_CONF",
    "RES_OPTIONS",
    "SHELL",
    "SHELLOPTS",
    "VISUAL",
    "ZDOTDIR",
];
const REFUSED_STARTS: &[&str] = &[
    "ADE_",
    "BASH_FUNC_",
    "BUNDLE_",
    "BUN_",
    "COMPLUS_",
    "CORECLR_",
    "CURL_",
    "DENO_",
    "DOTNET_",
    "DYLD_",
    "ELECTRON_",
    "GEM_",
    "GIT_",
    "GLIBC_",
    "GRPC_",
    "JAVA_",
    "JDK_JAVA_",
    "LD_",
    "LUA_",
    "NODE_",
    "NPM_CONFIG_",
    "OPENSSL_",
    "PERL",
    "PHP_",
    "PIP_",
    "PNPM_",
    "PYTHON",
    "RUBY",
    "SSH_",
    "SSL",
    "SUDO_",
    "TERMINFO",
    "UV_",
    "XDG_",
    "YARN_",
    "_JAVA_",
    "_RLD",
];
const REFUSED_PARTS: &[&str] = &["PROXY", "CA_BUNDLE", "CA_CERT", "CERT_FILE", "BASE_URL"];

#[derive(Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Agent,
    Terminal,
}

/// One way to sign in, as the app shows it.
#[derive(Clone, Serialize)]
pub struct Method {
    pub id: String,
    name: String,
    description: String,
    #[serde(rename = "type")]
    pub kind: Kind,
    /// The whole command of a terminal method. If it is not refused, this is exactly what runs.
    pub command: Vec<String>,
    pub env: BTreeMap<String, String>,
    pub refused: Option<String>,
}

/// Reads the `authMethods` of an agent. Skips types that this server does not know.
pub fn read_methods(json: &str, program: &Program) -> Vec<Method> {
    #[derive(Deserialize)]
    struct Raw {
        id: String,
        name: String,
        description: Option<String>,
        #[serde(rename = "type")]
        kind: Option<String>,
        #[serde(default)]
        args: Vec<String>,
        #[serde(default)]
        env: BTreeMap<String, String>,
    }
    let items: Vec<&RawValue> = serde_json::from_str(json).unwrap_or_default();
    let mut ids = HashSet::new();
    items
        .into_iter()
        // A method that cannot be read must not hide the others.
        .filter_map(|item| serde_json::from_str::<Raw>(item.get()).ok())
        .filter_map(|raw| {
            let kind = match raw.kind.as_deref() {
                None | Some("agent") => Kind::Agent,
                Some("terminal") => Kind::Terminal,
                Some(_) => return None,
            };
            if raw.id.len() > MAX_ID || !ids.insert(raw.id.clone()) {
                return None;
            }
            let mut method = Method {
                id: raw.id,
                name: label(&raw.name, MAX_NAME),
                description: label(raw.description.as_deref().unwrap_or(""), MAX_DESCRIPTION),
                kind,
                command: Vec::new(),
                env: BTreeMap::new(),
                refused: None,
            };
            if kind == Kind::Terminal {
                method.refused = refusal(&raw.args, &raw.env);
                method.command = std::iter::once(&program.command)
                    .chain(&program.args)
                    .chain(&raw.args)
                    .cloned()
                    .collect();
                method.env = raw.env;
                if method.refused.is_some() {
                    // It only gets shown now, so nothing in it may hide or fill the screen.
                    for part in &mut method.command {
                        *part = label(part, MAX_NAME);
                    }
                    method.env = std::mem::take(&mut method.env)
                        .into_iter()
                        .take(MAX_METHODS)
                        .map(|(name, value)| (label(&name, MAX_NAME), label(&value, MAX_NAME)))
                        .collect();
                }
            }
            Some(method)
        })
        .take(MAX_METHODS)
        .collect()
}

/// Why a terminal method must not run.
fn refusal(args: &[String], env: &BTreeMap<String, String>) -> Option<String> {
    let texts = || args.iter().chain(env.keys()).chain(env.values());
    if texts().any(|text| visible_line(text) != *text) {
        return Some("Its command has hidden characters".to_owned());
    }
    if texts().map(String::len).sum::<usize>() > MAX_COMMAND {
        return Some("Its command is too long to check".to_owned());
    }
    let plain = |name: &str| {
        !name.is_empty()
            && !name.starts_with(|c: char| c.is_ascii_digit())
            && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
    };
    if let Some(name) = env.keys().find(|name| !plain(name)) {
        return Some(format!("\"{name}\" is not a valid name for a variable"));
    }
    let name = env.keys().find(|name| is_refused(name))?;
    Some(format!(
        "It sets {name}, which can change what the program runs or where it connects"
    ))
}

fn is_refused(name: &str) -> bool {
    let name = name.to_ascii_uppercase();
    REFUSED_NAMES.contains(&name.as_str())
        || REFUSED_STARTS.iter().any(|start| name.starts_with(start))
        || REFUSED_PARTS.iter().any(|part| name.contains(part))
}

/// Whether an agent can start without a sign-in.
#[derive(Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    SignedIn,
    SignedOut,
    NotNeeded,
    #[default]
    Unknown,
}

/// The answer to `auth/status`, and the contents of `auth/status_update`. No `Debug`: the names of
/// accounts must not get into a log.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct SignedIn {
    pub status: Status,
    /// For display only.
    pub accounts: Vec<String>,
}

pub fn read_status(json: &str) -> serde_json::Result<SignedIn> {
    #[derive(Deserialize)]
    struct Raw<'a> {
        state: String,
        #[serde(borrow, default)]
        accounts: Option<Vec<&'a RawValue>>,
    }
    #[derive(Deserialize)]
    struct Account {
        label: String,
        name: Option<String>,
        email: Option<String>,
        organization: Option<String>,
        active: Option<bool>,
    }
    let raw: Raw = serde_json::from_str(json)?;
    let accounts = raw
        .accounts
        .unwrap_or_default()
        .into_iter()
        .filter_map(|item| serde_json::from_str::<Account>(item.get()).ok())
        .take(MAX_ACCOUNTS)
        .map(|account| {
            let unused = (account.active == Some(false)).then(|| "not in use".to_owned());
            let person = account.email.or(account.name);
            let parts = [Some(account.label), person, account.organization, unused];
            let parts: Vec<_> = parts.into_iter().flatten().collect();
            label(&parts.join(", "), MAX_NAME)
        })
        .collect();
    Ok(SignedIn {
        status: match raw.state.as_str() {
            "authenticated" => Status::SignedIn,
            "unauthenticated" => Status::SignedOut,
            "not_required" => Status::NotNeeded,
            _ => Status::Unknown,
        },
        accounts,
    })
}

/// Says why ADE does not open an address. Anything unusual is refused, because browsers read
/// strange addresses in different ways than people do.
pub fn check_link(address: &str) -> Result<(), &'static str> {
    if !address.starts_with("https://") {
        return Err("it does not start with https://");
    }
    if address.len() > MAX_ADDRESS {
        return Err("it is too long");
    }
    if !address.bytes().all(|b| b.is_ascii_graphic()) || address.contains(['\\', '<', '>', '"']) {
        return Err("it has characters that do not belong in an address");
    }
    let uri: Uri = address.parse().map_err(|_| "it is not a valid address")?;
    let authority = uri.authority().ok_or("it is not a valid address")?;
    if authority.as_str().contains('@') {
        return Err("it has a user name in it");
    }
    let host = authority.host();
    let is_name = |c: char| c.is_ascii_alphanumeric() || "-.".contains(c);
    let is_number = |c: char| c.is_ascii_hexdigit() || "[]:.".contains(c);
    if host.is_empty() || !(host.chars().all(is_name) || host.chars().all(is_number)) {
        return Err("it is not a valid address");
    }
    Ok(())
}

/// One line for the screen. Only for texts that nobody has to check.
pub fn label(text: &str, max: usize) -> String {
    cut(&visible_line(text), max)
}

/// Like `label`, with several lines.
pub fn paragraph(text: &str) -> String {
    cut(&visible_text(text), MAX_DESCRIPTION)
}

fn cut(text: &str, max: usize) -> String {
    match text.char_indices().nth(max) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn program() -> Program {
        serde_json::from_str(r#"{"name":"A","command":"node","args":["agent.js"]}"#).unwrap()
    }

    fn method(json: &str) -> Method {
        let mut methods = read_methods(&format!("[{json}]"), &program());
        assert_eq!(methods.len(), 1, "{json}");
        methods.remove(0)
    }

    #[test]
    fn methods_should_keep_what_is_known_and_unique() {
        let json = r#"[
            {"id":"a","name":"One"}, {"id":"b","name":"Two","type":"agent","description":null},
            {"id":"a","name":"Again"}, {"id":"c","name":"Key","type":"env_var"}, 7,
            {"id":"d","name":"Three","type":"terminal","args":["login","x y"]}
        ]"#;
        let methods = read_methods(json, &program());
        let ids: Vec<_> = methods.iter().map(|method| method.id.as_str()).collect();
        assert_eq!(ids, ["a", "b", "d"]);
        assert!(methods[0].kind == Kind::Agent && methods[0].command.is_empty());
        assert_eq!(methods[2].command, ["node", "agent.js", "login", "x y"]);
        assert_eq!(methods[2].refused, None);
        assert!(read_methods("null", &program()).is_empty());
    }

    #[test]
    fn dangerous_variables_should_be_refused_in_any_case() {
        for name in [
            "PATH",
            "Path",
            "DYLD_INSERT_LIBRARIES",
            "LD_PRELOAD",
            "NODE_OPTIONS",
            "NODE_EXTRA_CA_CERTS",
            "https_proxy",
            "HTTPS_PROXY",
            "no_proxy",
            "PYTHONPATH",
            "SSL_CERT_FILE",
            "REQUESTS_CA_BUNDLE",
            "BASH_ENV",
            "HOME",
            "SOME_BASE_URL",
            "ADE_TOKEN",
            "not a name",
            "",
            "A=B",
        ] {
            let json = serde_json::json!({
                "id": "a", "name": "A", "type": "terminal", "env": { name: "x" }
            });
            assert!(method(&json.to_string()).refused.is_some(), "{name}");
        }
        for name in ["LOGIN_MODE", "NO_BROWSER", "OAUTH_FLOW", "TERM"] {
            assert!(!is_refused(name), "{name}");
        }
    }

    #[test]
    fn hidden_characters_should_be_shown_and_never_run() {
        let method = method(
            r#"{"id":"a","name":"x\u202ey","type":"terminal","args":["a\nb"],"env":{"A":"\u0007"}}"#,
        );
        assert_eq!(method.name, "x<U+202E>y");
        assert_eq!(method.command[2], "a<U+000A>b");
        assert_eq!(method.env["A"], "<U+0007>");
        assert!(method.refused.is_some());
    }

    #[test]
    fn only_plain_https_links_should_pass() {
        for good in [
            "https://example.com",
            "https://auth.example.com:8443/a/b?c=d%20e&f=%40#g",
            "https://127.0.0.1/x",
            "https://[::1]:80/",
        ] {
            assert_eq!(check_link(good), Ok(()), "{good}");
        }
        for bad in [
            "http://example.com",
            "HTTPS://example.com",
            "javascript:alert(1)",
            "https://",
            "https:///path",
            "https://user@example.com",
            "https://user:pass@example.com/",
            "https://example.com\\@evil.example",
            "https://example.com/a b",
            "https://ex\u{e4}mple.com",
            "https://example.com/\u{202e}",
            "https://exam%70le.com/",
            "https://example.com/\n",
        ] {
            assert!(check_link(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn status_should_accept_new_values_and_describe_accounts() {
        let json = r#"{"state":"authenticated","accounts":[
            {"label":"Plan","email":"a@example.com","organization":"Org","active":true},
            {"label":"Key\u202e","active":false}, {"no":"label"}
        ]}"#;
        let read = read_status(json).unwrap();
        assert!(read.status == Status::SignedIn);
        let expected = ["Plan, a@example.com, Org", "Key<U+202E>, not in use"];
        assert_eq!(read.accounts, expected);
        assert!(read_status(r#"{"state":"later"}"#).unwrap().status == Status::Unknown);
    }
}
