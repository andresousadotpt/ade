//! Reads the answers of the registries. What is only shown gets its hidden characters made visible.
//! What is used must be as the standard says, or the entry is left out.

use std::borrow::Cow;
use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};

use crate::connected::Address;
use crate::describe::{is_hidden, shorten, visible_line, visible_text};
use crate::environment::check_with_command;

/// The list had 46 when this was written.
const MAX_AGENTS: usize = 500;
const MAX_NAME: usize = 100;
const MAX_ABOUT: usize = 600;
const MAX_WORD: usize = 300;
const MAX_ARGS: usize = 50;
const MAX_ARG: usize = 1_000;
const MAX_FIELDS: usize = 32;
const MAX_WAYS: usize = 30;

/// Text for the user, and whether something was hidden in any of it.
#[derive(Default)]
struct Shown {
    hidden: bool,
}

impl Shown {
    fn line(&mut self, text: &str, max: usize) -> String {
        let shown = visible_line(text.trim());
        self.hidden |= matches!(shown, Cow::Owned(_));
        shorten(shown.into_owned(), max)
    }

    fn text(&mut self, text: &str, max: usize) -> String {
        let shown = visible_text(text.trim());
        self.hidden |= matches!(shown, Cow::Owned(_));
        shorten(shown.into_owned(), max)
    }
}

fn text<'a>(value: &'a Value, name: &str) -> &'a str {
    value[name].as_str().unwrap_or_default()
}

/// An address that the user can open. Anything else is nothing.
fn page(text: &str) -> Option<String> {
    let address = Address::read(text).ok()?;
    (!address.is_here() && text.starts_with("https://")).then(|| address.to_string())
}

/// Letters, numbers and these signs.
fn plain(text: &str, signs: &str, max: usize) -> bool {
    !text.is_empty()
        && text.len() <= max
        && text
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || signs.contains(char::from(byte)))
}

/// Like `1.2.3-beta.1+build`. No range, no tag and no address.
fn is_version(text: &str) -> bool {
    plain(text, ".-+_", 80)
        && text.bytes().any(|byte| byte.is_ascii_digit())
        && !text.starts_with(['-', '.'])
}

/// Like `1.2.3-beta.1+build`. npm reads everything shorter as a range, and every word as a tag.
fn is_npm_version(text: &str) -> bool {
    let (numbers, rest) = text.split_at(text.find(['-', '+']).unwrap_or(text.len()));
    let is_number = |part: &str| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit());
    let count = numbers.split('.').count();
    plain(text, ".-+", 80) && count == 3 && numbers.split('.').all(is_number) && rest.len() != 1
}

/// What npm calls a package: `name` or `@scope/name`.
fn is_npm(text: &str) -> bool {
    let part = |part: &str| plain(part, "-._~", 100) && !part.starts_with(['.', '-']);
    match text.strip_prefix('@') {
        Some(rest) => rest
            .split_once('/')
            .is_some_and(|(scope, name)| part(scope) && part(name)),
        None => part(text),
    }
}

fn is_pypi(text: &str) -> bool {
    plain(text, "-._", 100) && text.starts_with(|c: char| c.is_ascii_alphanumeric())
}

fn arguments(value: &Value) -> Option<Vec<String>> {
    if value.is_null() {
        return Some(Vec::new());
    }
    let all = value.as_array()?;
    if all.len() > MAX_ARGS {
        return None;
    }
    all.iter().map(argument).collect()
}

fn argument(value: &Value) -> Option<String> {
    let text = value.as_str()?;
    (text.len() <= MAX_ARG && !text.contains(is_hidden)).then(|| text.to_owned())
}

fn variables(value: &Value) -> Option<BTreeMap<String, String>> {
    if value.is_null() {
        return Some(BTreeMap::new());
    }
    let all = value.as_object()?;
    if all.len() > MAX_FIELDS {
        return None;
    }
    all.iter()
        .map(|(name, value)| {
            check_with_command(name).ok()?;
            Some((name.clone(), argument(value)?))
        })
        .collect()
}

// ---- Agents ----

/// How an agent comes to a server, and how it starts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Way {
    Program {
        url: String,
        sha256: Option<String>,
        /// Seen from its folder, without `./`.
        command: String,
        args: Vec<String>,
        env: BTreeMap<String, String>,
    },
    Npm {
        package: String,
        version: String,
        args: Vec<String>,
        env: BTreeMap<String, String>,
    },
    Uv {
        package: String,
        version: String,
        args: Vec<String>,
        env: BTreeMap<String, String>,
    },
}

impl Way {
    pub fn env(&self) -> &BTreeMap<String, String> {
        match self {
            Self::Program { env, .. } | Self::Npm { env, .. } | Self::Uv { env, .. } => env,
        }
    }
}

/// The kinds of files that a download can be.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    TarGz,
    TarBz2,
    Zip,
    /// The program itself.
    Bare,
}

impl Format {
    /// By the end of the address. Nothing for one that ADE can't unpack.
    pub fn of(url: &str) -> Option<Self> {
        let path = url.split(['?', '#']).next().unwrap_or_default();
        let name = path.rsplit('/').next().unwrap_or_default();
        let name = name.to_ascii_lowercase();
        let ends = |ends: &[&str]| ends.iter().any(|end| name.ends_with(end));
        Some(if ends(&[".tar.gz", ".tgz"]) {
            Self::TarGz
        } else if ends(&[".tar.bz2", ".tbz2", ".tbz"]) {
            Self::TarBz2
        } else if ends(&[".zip"]) {
            Self::Zip
        } else if ends(&[
            ".tar", ".xz", ".txz", ".zst", ".gz", ".bz2", ".7z", ".rar", ".dmg", ".pkg", ".deb",
            ".rpm", ".msi", ".exe", ".apk", ".whl", ".jar",
        ]) {
            return None;
        } else {
            Self::Bare
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentEntry {
    pub id: String,
    pub name: String,
    pub version: String,
    pub about: String,
    /// Only what the entry says.
    pub authors: Vec<String>,
    pub license: String,
    pub website: Option<String>,
    pub repository: Option<String>,
    /// The one that it has the name of.
    #[serde(default)]
    pub looks_like: Option<String>,
    /// Where its picture is.
    #[serde(skip)]
    pub icon: Option<String>,
    /// For this system, the best first. Empty when there is none.
    #[serde(skip)]
    pub ways: Vec<Way>,
    /// Something in its texts was hidden.
    pub hidden: bool,
}

/// An id that can also be the name of a folder.
pub fn is_agent_id(text: &str) -> bool {
    plain(text, "-_", 64)
        && !text.starts_with(['-', '_'])
        && !text.bytes().any(|b| b.is_ascii_uppercase())
}

/// The names of this system in the registry, the best first.
pub fn platforms() -> Vec<String> {
    let system = if cfg!(target_os = "macos") {
        "darwin"
    } else {
        "linux"
    };
    let plain = format!("{system}-{}", std::env::consts::ARCH);
    let is_musl = system == "linux"
        && std::fs::read_dir("/lib").is_ok_and(|files| {
            files.flatten().any(|file| {
                let name = file.file_name();
                name.as_encoded_bytes().starts_with(b"ld-musl-")
            })
        })
        // Some have both.
        && !std::path::Path::new("/etc/debian_version").exists();
    if is_musl {
        vec![format!("{plain}-musl")]
    } else {
        vec![plain]
    }
}

/// The agents, and how many entries ADE can't read. Nothing when this is no list.
pub fn agents(answer: &Value, platforms: &[String]) -> Option<(Vec<AgentEntry>, usize)> {
    let all = answer["agents"].as_array()?;
    let mut read: Vec<AgentEntry> = Vec::new();
    for entry in all {
        if read.len() < MAX_AGENTS
            && let Some(entry) = agent(entry, platforms)
            && !read.iter().any(|known| known.id == entry.id)
        {
            read.push(entry);
        }
    }
    let left_out = all.len() - read.len();
    Some((read, left_out))
}

fn agent(entry: &Value, platforms: &[String]) -> Option<AgentEntry> {
    let (id, version) = (text(entry, "id"), text(entry, "version"));
    if !is_agent_id(id) || !is_version(version) || text(entry, "name").trim().is_empty() {
        return None;
    }
    let mut shown = Shown::default();
    let authors = entry["authors"].as_array().into_iter().flatten();
    let authors: Vec<_> = authors
        .filter_map(Value::as_str)
        // The address of an email is of no use here.
        .map(|name| name.split('<').next().unwrap_or_default().trim())
        .filter(|name| !name.is_empty() && !name.contains('@'))
        .take(10)
        .map(|name| shown.line(name, MAX_NAME))
        .collect();
    let given = &entry["distribution"];
    let binary = platforms.iter().map(|name| &given["binary"][name]);
    let mut ways: Vec<_> = { binary }.filter_map(program).collect();
    ways.extend(
        package(&given["npx"], '@')
            .filter(|(name, version, ..)| is_npm(name) && is_npm_version(version))
            .map(|(package, version, args, env)| Way::Npm {
                package,
                version,
                args,
                env,
            }),
    );
    let uvx = &given["uvx"];
    let uvx = package(uvx, '@').or_else(|| package(uvx, '='));
    ways.extend(
        uvx.filter(|(name, ..)| is_pypi(name))
            .map(|(package, version, args, env)| Way::Uv {
                package,
                version,
                args,
                env,
            }),
    );
    Some(AgentEntry {
        id: id.to_owned(),
        name: shown.line(text(entry, "name"), MAX_NAME),
        version: version.to_owned(),
        about: shown.text(text(entry, "description"), MAX_ABOUT),
        authors,
        license: shown.line(text(entry, "license"), MAX_NAME),
        website: page(text(entry, "website")),
        repository: page(text(entry, "repository")),
        looks_like: None,
        icon: Address::read(text(entry, "icon"))
            .ok()
            .map(|address| address.to_string()),
        ways,
        hidden: shown.hidden,
    })
}

fn program(given: &Value) -> Option<Way> {
    let url = text(given, "archive");
    let address = Address::read(url).ok()?;
    let format = Format::of(url)?;
    let command = text(given, "cmd").strip_prefix("./")?;
    let fits = plain(command, "-._+@/", MAX_WORD)
        && command
            .split('/')
            .all(|part| !part.is_empty() && part != "." && part != "..")
        && (format != Format::Bare || !command.contains('/'));
    let sha256 = match given.get("sha256").filter(|hash| !hash.is_null()) {
        Some(hash) => {
            let hash = hash.as_str()?.to_ascii_lowercase();
            // One that can't be right is worse than none.
            crate::unhex::<32>(&hash)?;
            Some(hash)
        }
        None => None,
    };
    fits.then_some(())?;
    Some(Way::Program {
        url: address.to_string(),
        sha256,
        command: command.to_owned(),
        args: arguments(&given["args"])?,
        env: variables(&given["env"])?,
    })
}

type Package = (String, String, Vec<String>, BTreeMap<String, String>);

/// `name@1.2.3`, or `name==1.2.3`. Always with a version.
fn package(given: &Value, sign: char) -> Option<Package> {
    let (name, version) = text(given, "package").rsplit_once(sign)?;
    let name = if sign == '=' {
        name.strip_suffix('=')?
    } else {
        name
    };
    is_version(version).then_some(())?;
    Some((
        name.to_owned(),
        version.to_owned(),
        arguments(&given["args"])?,
        variables(&given["env"])?,
    ))
}

/// Of everything that an installation uses, and of what the user saw about it.
pub fn print(entry: &AgentEntry, way: &Way) -> String {
    let text = serde_json::to_vec(&(entry, way)).unwrap_or_default();
    crate::hex(&Sha256::digest(text))
}

// ---- Apps ----

/// A value that an app needs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Field {
    pub name: String,
    pub about: String,
    pub required: bool,
    pub secret: bool,
    /// What the entry puts in. The user can change it.
    pub value: Option<String>,
    /// What stands around the value of the user, such as `Bearer `.
    pub before: String,
    pub after: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppWay {
    /// As `place` of connected apps.
    pub place: Map<String, Value>,
    pub fields: Vec<Field>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppEntry {
    /// Its name in the registry, such as `com.notion/mcp`.
    pub id: String,
    pub name: String,
    pub version: String,
    pub about: String,
    /// The domain or the account that the registry has checked.
    pub publisher: String,
    /// The publisher of the one that it has the name of.
    pub looks_like: Option<String>,
    /// Where its addresses are, when that isn't at the domain of its publisher.
    pub elsewhere: Option<String>,
    pub website: Option<String>,
    pub repository: Option<String>,
    pub ways: Vec<AppWay>,
    /// Ways that can't be filled in.
    pub left: Vec<&'static str>,
    pub hidden: bool,
}

/// The entry of an app, in the answer of the registry for it alone or in a list.
pub fn app(answer: &Value) -> Option<AppEntry> {
    let entry = &answer["server"];
    let id = text(entry, "name");
    let (space, rest) = id.split_once('/')?;
    if !plain(space, ".-", 200) || !plain(rest, "._-", 200) || !space.contains('.') {
        return None;
    }
    let about = &answer["_meta"]["io.modelcontextprotocol.registry/official"];
    if about["status"]
        .as_str()
        .is_some_and(|state| state != "active")
    {
        return None;
    }
    let publisher = publisher(space);
    let mut shown = Shown::default();
    let mut left = Vec::new();
    let mut ways = Vec::new();
    let mut places = Vec::new();
    for remote in entry["remotes"].as_array().into_iter().flatten() {
        match address(remote, &mut shown) {
            Ok((way, host)) => {
                ways.push(way);
                places.push(host);
            }
            Err(why) => left.push(why),
        }
    }
    for package in entry["packages"].as_array().into_iter().flatten() {
        match command(package, &mut shown) {
            Ok(way) => ways.push(way),
            Err(why) => left.push(why),
        }
    }
    ways.truncate(MAX_WAYS);
    left.sort_unstable();
    left.dedup();
    if ways.is_empty() && left.is_empty() {
        return None;
    }
    let title = text(entry, "title");
    let name = if title.trim().is_empty() {
        // The name of who made it says more than `mcp`.
        let last = publisher.rsplit('/').next().unwrap_or_default();
        let last = last.strip_prefix("www.").unwrap_or(last);
        match rest {
            "mcp" | "server" | "mcp-server" => last,
            rest => rest,
        }
    } else {
        title
    };
    let is_home = |host: &String| {
        *host == publisher
            || host
                .strip_suffix(&publisher)
                .is_some_and(|start| start.ends_with('.'))
    };
    Some(AppEntry {
        id: id.to_owned(),
        name: shown.line(name, MAX_NAME),
        version: shown.line(text(entry, "version"), MAX_NAME),
        about: shown.text(text(entry, "description"), MAX_ABOUT),
        elsewhere: places.iter().find(|host| !is_home(host)).cloned(),
        looks_like: None,
        publisher,
        website: page(text(entry, "websiteUrl")),
        repository: page(text(&entry["repository"], "url")),
        ways,
        left,
        hidden: shown.hidden,
    })
}

/// `com.notion` is `notion.com`, and `io.github.acme` is the account of acme there.
fn publisher(space: &str) -> String {
    let space = space.to_ascii_lowercase();
    if let Some(account) = space.strip_prefix("io.github.") {
        return format!("github.com/{account}");
    }
    let parts: Vec<_> = space.rsplit('.').collect();
    parts.join(".")
}

const OLDER: &str = "the older connection (SSE)";
const PARTS: &str = "an address or a command with parts that you have to write yourself";
const KIND: &str = "a kind of package that ADE can't start";
const STRANGE: &str = "something that ADE can't read";

fn address(remote: &Value, shown: &mut Shown) -> Result<(AppWay, String), &'static str> {
    if remote["type"] == "sse" {
        return Err(OLDER);
    }
    let url = text(remote, "url");
    if url.contains('{') {
        return Err(PARTS);
    }
    let address = Address::read(url).map_err(|_| STRANGE)?;
    if address.is_here() || remote["type"] != "streamable-http" {
        return Err(STRANGE);
    }
    let fields = fields(&remote["headers"], shown, |name| {
        plain(name, "-_", 100) && !name.to_ascii_lowercase().starts_with("mcp-")
    })?;
    let mut place = Map::new();
    place.insert("url".to_owned(), address.to_string().into());
    Ok((AppWay { place, fields }, address.host().to_owned()))
}

fn command(package: &Value, shown: &mut Shown) -> Result<AppWay, &'static str> {
    let (name, version) = (text(package, "identifier"), text(package, "version"));
    let (command, mut args) = match text(package, "registryType") {
        "npm" if is_npm(name) && is_npm_version(version) => {
            ("npx", vec!["-y".to_owned(), format!("{name}@{version}")])
        }
        "pypi" if is_pypi(name) && is_version(version) => {
            ("uvx", vec![format!("{name}=={version}")])
        }
        "npm" | "pypi" => return Err(STRANGE),
        _ => return Err(KIND),
    };
    if package["transport"]["type"] != "stdio" {
        return Err(KIND);
    }
    for base in ["registryBaseUrl", "registryBaseURL"] {
        let usual = ["https://registry.npmjs.org", "https://pypi.org", ""];
        if !usual.contains(&text(package, base).trim_end_matches('/')) {
            return Err(KIND);
        }
    }
    // Before the package stands only what `-y` says already.
    let before = package["runtimeArguments"].as_array().into_iter().flatten();
    for one in before {
        let is_yes = ["-y", "--yes"].contains(&text(one, "value"))
            || ["-y", "--yes"].contains(&text(one, "name"));
        if !is_yes && (one["isRequired"] == true || !text(one, "value").is_empty()) {
            return Err(PARTS);
        }
    }
    for one in package["packageArguments"].as_array().into_iter().flatten() {
        let (flag, value) = (text(one, "name"), text(one, "value"));
        let value = if value.is_empty() && one["isRequired"] == true {
            text(one, "default")
        } else {
            value
        };
        if value.is_empty() || value.contains('{') {
            if one["isRequired"] == true || value.contains('{') {
                return Err(PARTS);
            }
            continue;
        }
        if one["type"] == "named" && !flag.is_empty() {
            args.push(argument(&flag.into()).ok_or(STRANGE)?);
        }
        args.push(argument(&value.into()).ok_or(STRANGE)?);
    }
    if args.len() > MAX_ARGS {
        return Err(STRANGE);
    }
    let fields = fields(&package["environmentVariables"], shown, |name| {
        check_with_command(name).is_ok()
    })?;
    let mut place = Map::new();
    place.insert("command".to_owned(), command.into());
    place.insert("args".to_owned(), args.into());
    Ok(AppWay { place, fields })
}

/// Questions for the user. One that has to be there and can't be asked makes the whole way useless.
fn fields(
    given: &Value,
    shown: &mut Shown,
    fits: impl Fn(&str) -> bool,
) -> Result<Vec<Field>, &'static str> {
    let mut all: Vec<Field> = Vec::new();
    for one in given.as_array().into_iter().flatten() {
        let name = text(one, "name");
        let required = one["isRequired"] == true;
        if !fits(name) || all.len() >= MAX_FIELDS {
            if required {
                return Err(STRANGE);
            }
            continue;
        }
        if all
            .iter()
            .any(|known| known.name.eq_ignore_ascii_case(name))
        {
            continue;
        }
        let (value, before, after) = around(text(one, "value"));
        // Without a value of the user, a program has its own.
        let value = value.or_else(|| {
            let usual = text(one, "default");
            (required && !usual.is_empty()).then(|| usual.to_owned())
        });
        if [value.as_deref().unwrap_or_default(), &before, &after]
            .iter()
            .any(|text| text.len() > MAX_ARG || text.contains(is_hidden))
        {
            return Err(STRANGE);
        }
        all.push(Field {
            name: name.to_owned(),
            about: shown.line(text(one, "description"), MAX_WORD),
            required,
            secret: one["isSecret"] == true,
            value,
            before,
            after,
        });
    }
    // What is needed comes first.
    all.sort_by_key(|field| !field.required);
    Ok(all)
}

/// `Bearer {token}` is a question with something in front of it.
fn around(text: &str) -> (Option<String>, String, String) {
    let nothing = (None, String::new(), String::new());
    if text.is_empty() {
        return nothing;
    }
    let Some((before, rest)) = text.split_once('{') else {
        return (Some(text.to_owned()), String::new(), String::new());
    };
    match rest.split_once('}') {
        Some((_, after)) if !after.contains('{') => (None, before.to_owned(), after.to_owned()),
        _ => nothing,
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn here() -> Vec<String> {
        vec!["linux-x86_64".to_owned()]
    }

    fn one(change: impl Fn(&mut Value)) -> Option<AgentEntry> {
        let mut entry = json!({
            "id": "acme", "name": "Acme", "version": "1.2.3", "description": "Writes code",
            "authors": ["Acme <hello@acme.example>", "someone@acme.example"], "license": "MIT",
            "website": "https://acme.example", "repository": "http://acme.example",
            "icon": "https://cdn.example/acme.svg",
            "distribution": {
                "binary": { "linux-x86_64": {
                    "archive": "https://acme.example/acme.tar.gz", "cmd": "./bin/acme",
                    "sha256": "AB".repeat(32), "args": ["acp"], "env": { "ACME_ACP": "1" },
                } },
                "npx": { "package": "@acme/cli@1.2.3" },
                "uvx": { "package": "acme==1.2.3", "args": ["-x"] },
            },
        });
        change(&mut entry);
        agents(&json!({ "agents": [entry] }), &here())?.0.pop()
    }

    #[test]
    fn an_agent_should_be_read_with_all_its_ways() {
        let entry = one(|_| {}).unwrap();
        assert_eq!(entry.authors, ["Acme"]);
        assert_eq!(entry.website.as_deref(), Some("https://acme.example/"));
        assert_eq!(entry.repository, None);
        assert!(!entry.hidden);
        let [
            Way::Program {
                sha256, command, ..
            },
            Way::Npm {
                package, version, ..
            },
            Way::Uv { .. },
        ] = &entry.ways[..]
        else {
            panic!("{:?}", entry.ways);
        };
        assert_eq!(
            (sha256.as_ref().unwrap(), command.as_str()),
            (&"ab".repeat(32), "bin/acme")
        );
        assert_eq!((package.as_str(), version.as_str()), ("@acme/cli", "1.2.3"));
        // A print changes with anything that counts.
        let before = print(&entry, &entry.ways[0]);
        let other =
            one(|entry| entry["distribution"]["binary"]["linux-x86_64"]["args"][0] = "x".into());
        let other = other.unwrap();
        assert_ne!(before, print(&other, &other.ways[0]));
        assert_ne!(before, print(&entry, &entry.ways[1]));
    }

    #[test]
    fn what_is_hidden_should_be_shown_or_refused() {
        let entry = one(|entry| entry["name"] = "Ac\u{200b}me".into()).unwrap();
        assert!(entry.hidden && entry.name == "Ac<U+200B>me");
        for bad in ["ac\u{200b}me", "../acme", "", "Acme", "-acme", ".acme"] {
            assert_eq!(one(|entry| entry["id"] = bad.into()), None, "{bad:?}");
        }
        for bad in ["1.2\u{202e}", "latest", "^1", "1 2", "../1"] {
            assert_eq!(one(|entry| entry["version"] = bad.into()), None, "{bad:?}");
        }
    }

    #[test]
    fn a_range_or_a_tag_should_be_no_version_of_npm() {
        let ways = |version: &str| {
            let package = format!("@acme/cli@{version}");
            let read = one(|entry| entry["distribution"]["npx"]["package"] = (&*package).into());
            read.unwrap().ways.len()
        };
        for good in ["1.2.3", "1.2.3-beta.1", "1.2.3+4", "0.0.0-x-y+z"] {
            assert_eq!(ways(good), 3, "{good}");
        }
        for bad in [
            "1", "1.2", "1.x", "1.2.x", "beta1", "x1", "1_0", "1.2.3-", "v1.2.3", "1.2.3.4",
        ] {
            assert_eq!(ways(bad), 2, "{bad}");
        }
    }

    #[test]
    fn a_way_that_is_not_safe_should_be_left_out() {
        let ways = |change: &dyn Fn(&mut Value)| {
            one(|entry| change(&mut entry["distribution"]))
                .unwrap()
                .ways
                .len()
        };
        assert_eq!(ways(&|_| {}), 3);
        let binary = |name: &'static str, value: Value| {
            move |given: &mut Value| given["binary"]["linux-x86_64"][name] = value.clone()
        };
        for (name, value) in [
            ("archive", json!("http://acme.example/a.zip")),
            ("archive", json!("https://acme.example/a.tar.xz")),
            ("archive", json!("https://acme.example/acme")),
            ("cmd", json!("acme")),
            ("cmd", json!("./../acme")),
            ("cmd", json!("/bin/sh")),
            ("cmd", json!("./a//b")),
            ("cmd", json!("./a b")),
            ("sha256", json!("ab")),
            ("sha256", json!(1)),
            ("args", json!(["a\u{200b}"])),
            ("args", json!("acp")),
            ("env", json!({ "LD_PRELOAD": "x" })),
            ("env", json!({ "UV_INDEX_URL": "x" })),
            ("env", json!({ "A": 1 })),
        ] {
            assert_eq!(ways(&binary(name, value.clone())), 2, "{name} {value}");
        }
        assert_eq!(ways(&binary("sha256", Value::Null)), 3);
        for package in [
            "@acme/cli",
            "@acme/cli@latest",
            "git+https://a@1.0",
            "--x@1.0",
            "a b@1.0",
            "../a@1.0",
        ] {
            assert_eq!(
                ways(&|given| given["npx"]["package"] = package.into()),
                2,
                "{package}"
            );
        }
        for package in ["acme", "acme>=1", "acme==latest", "-r==1", "a[b]==1"] {
            assert_eq!(
                ways(&|given| given["uvx"]["package"] = package.into()),
                2,
                "{package}"
            );
        }
    }

    fn registry(server: Value) -> Option<AppEntry> {
        app(&json!({ "server": server }))
    }

    #[test]
    fn an_app_should_say_who_made_it_and_where_it_is() {
        let of = |name: &str, url: &str| {
            let remote = json!({ "type": "streamable-http", "url": url });
            registry(json!({ "name": name, "version": "1", "remotes": [remote] })).unwrap()
        };
        let notion = of("com.notion/mcp", "https://mcp.notion.com/mcp");
        assert_eq!((&*notion.publisher, notion.elsewhere), ("notion.com", None));
        assert_eq!(notion.name, "notion.com");
        let other = of("com.notion/mcp", "https://mcp.notnotion.com/mcp");
        assert_eq!(other.elsewhere.as_deref(), Some("mcp.notnotion.com"));
        let person = of("io.github.acme/tickets", "https://tickets.example/mcp");
        assert_eq!(&*person.publisher, "github.com/acme");
        assert_eq!(person.name, "tickets");
        assert!(person.elsewhere.is_some());
        assert_eq!(
            registry(json!({ "name": "com.acme/x", "version": "1" })),
            None
        );
        assert_eq!(registry(json!({ "name": "acme", "version": "1" })), None);
    }

    #[test]
    fn the_questions_of_an_app_should_be_asked() {
        let entry = registry(json!({
            "name": "com.acme/x", "version": "1.0.0",
            "remotes": [
                { "type": "streamable-http", "url": "https://acme.com/mcp", "headers": [
                    { "name": "Authorization", "value": "Bearer {key}", "isSecret": true, "isRequired": true },
                    { "name": "X-Two", "value": "{a}{b}" },
                    { "name": "X-Team", "value": "acme" },
                ] },
                { "type": "sse", "url": "https://acme.com/sse" },
                { "type": "streamable-http", "url": "https://{team}.acme.com/mcp" },
            ],
            "packages": [
                { "registryType": "npm", "identifier": "@acme/x", "version": "1.0.0",
                  "transport": { "type": "stdio" },
                  "runtimeArguments": [{ "type": "positional", "value": "-y" }],
                  "packageArguments": [
                      { "type": "named", "name": "--mode", "value": "read" },
                      { "type": "named", "name": "--optional" },
                      { "type": "positional", "value": "serve" },
                  ],
                  "environmentVariables": [
                      { "name": "ACME_URL", "default": "https://acme.com" },
                      { "name": "ACME_KEY", "isRequired": true, "isSecret": true, "description": "Your key" },
                      { "name": "UV_INDEX", "description": "no" },
                  ] },
                { "registryType": "oci", "identifier": "acme/x", "transport": { "type": "stdio" } },
                { "registryType": "pypi", "identifier": "acme-x", "version": "1.0.0",
                  "transport": { "type": "stdio" },
                  "packageArguments": [{ "type": "positional", "isRequired": true }] },
            ],
        }))
        .unwrap();
        assert_eq!(entry.ways.len(), 2);
        let first = &entry.ways[0].fields;
        assert_eq!((&*first[0].before, &first[0].value), ("Bearer ", &None));
        assert_eq!((&*first[1].before, &first[1].value), ("", &None));
        assert_eq!(first[2].value.as_deref(), Some("acme"));
        let second = &entry.ways[1];
        assert_eq!(
            Value::from(second.place.clone()),
            json!({ "command": "npx", "args": ["-y", "@acme/x@1.0.0", "--mode", "read", "serve"] })
        );
        let names: Vec<_> = second.fields.iter().map(|field| &*field.name).collect();
        assert_eq!(names, ["ACME_KEY", "ACME_URL"]);
        assert_eq!(second.fields[1].value, None);
        assert_eq!(entry.left, [KIND, PARTS, OLDER]);
    }

    #[test]
    fn a_package_from_another_place_should_not_be_offered() {
        let of = |change: &dyn Fn(&mut Value)| {
            let mut package = json!({
                "registryType": "npm", "identifier": "x", "version": "1.0.0",
                "transport": { "type": "stdio" },
            });
            change(&mut package);
            registry(json!({ "name": "com.acme/x", "version": "1", "packages": [package] }))
                .unwrap()
                .ways
                .len()
        };
        assert_eq!(of(&|_| {}), 1);
        assert_eq!(
            of(&|one| one["registryBaseUrl"] = "https://registry.npmjs.org".into()),
            1
        );
        assert_eq!(
            of(&|one| one["registryBaseUrl"] = "https://evil.example".into()),
            0
        );
        assert_eq!(of(&|one| one["version"] = "latest".into()), 0);
        assert_eq!(
            of(&|one| one["identifier"] = "https://evil.example/x.tgz".into()),
            0
        );
        assert_eq!(
            of(&|one| one["runtimeArguments"] = json!([{ "value": "--registry=x" }])),
            0
        );
    }

    #[test]
    fn the_copies_that_come_with_ade_should_be_read() {
        for system in ["linux-x86_64", "linux-aarch64", "darwin-aarch64"] {
            let (read, left_out) =
                agents(&super::super::own_agents(), &[system.to_owned()]).unwrap();
            assert!(
                read.len() > 40 && left_out == 0,
                "{} {left_out}",
                read.len()
            );
            let without: Vec<_> = read.iter().filter(|one| one.ways.is_empty()).collect();
            assert!(without.len() < 6, "{system}: {without:?}");
        }
        for (pick, answer) in super::super::picks().iter().zip(super::super::own_apps()) {
            let entry = app(&answer).unwrap();
            assert_eq!(entry.id, pick.id);
            assert!(!entry.ways.is_empty() && !entry.hidden, "{}", pick.id);
        }
    }
}
