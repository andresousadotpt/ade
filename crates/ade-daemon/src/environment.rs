//! The environment of the programs that ADE starts for an agent. They do not inherit the one of
//! this server, which can hold the user's keys. They get only what is listed here.
//!
//! The names of variables are checked here too, because the two lists belong together.

use std::ffi::{OsStr, OsString};

/// What programs need to find their files, to speak the right language and to reach the network.
const PASSED_ON: &[&str] = &[
    "HOME",
    "PATH",
    "USER",
    "LOGNAME",
    "SHELL",
    "LANG",
    "TMPDIR",
    "TZ",
    "TERM",
    "COLORTERM",
    "SSH_AUTH_SOCK",
    "NODE_EXTRA_CA_CERTS",
    "SSL_CERT_FILE",
    "SSL_CERT_DIR",
    "__CF_USER_TEXT_ENCODING",
];
const PASSED_ON_STARTS: &[&str] = &["LC_", "XDG_"];
/// In small or in capital letters.
const PROXIES: &[&str] = &[
    "HTTP_PROXY",
    "HTTPS_PROXY",
    "ALL_PROXY",
    "NO_PROXY",
    "FTP_PROXY",
];

/// Names that change how programs start or where they connect. No variable may have one. The list can
/// never be complete, so the user also sees which secrets nobody has looked at.
const REFUSED: &[&str] = &[
    "PATH",
    "HOME",
    "SHELL",
    "USER",
    "LOGNAME",
    "TMPDIR",
    "IFS",
    "ENV",
    "BASH_ENV",
    "ZDOTDIR",
    "PROMPT_COMMAND",
    "NODE_OPTIONS",
    "NODE_PATH",
    "NODE_EXTRA_CA_CERTS",
    "JAVA_TOOL_OPTIONS",
    "JDK_JAVA_OPTIONS",
    "_JAVA_OPTIONS",
    "DOTNET_STARTUP_HOOKS",
    "RUBYOPT",
    "RUBYLIB",
    "PERL5OPT",
    "PERL5LIB",
    "PERL5DB",
    "LUA_INIT",
    "PHPRC",
    "PHP_INI_SCAN_DIR",
    "MAKEFLAGS",
    "GNUMAKEFLAGS",
    "MFLAGS",
    "RUSTC",
    "RUSTDOC",
    "RUSTC_WRAPPER",
    "RUSTC_WORKSPACE_WRAPPER",
    "PSQLRC",
    "OPENSSL_CONF",
    "OPENSSL_MODULES",
    "OPENSSL_ENGINES",
    "SSH_AUTH_SOCK",
    "SSL_CERT_FILE",
    "SSL_CERT_DIR",
    "__CF_USER_TEXT_ENCODING",
];
const REFUSED_STARTS: &[&str] = &[
    "LD_",
    "DYLD_",
    "GIT_",
    "PYTHON",
    "NPM_CONFIG_",
    "ADE_",
    "XDG_",
];
/// Names that say where tools like `npx`, `uvx` and `docker` get a program from.
const SOURCES: &[&str] = &[
    "GOPROXY",
    "GOFLAGS",
    "GOENV",
    "GOPATH",
    "GOROOT",
    "GOSUMDB",
    "GONOSUMDB",
    "GONOSUMCHECK",
    "GOPRIVATE",
    "GOINSECURE",
    "GOTOOLCHAIN",
    "DOCKER_HOST",
    "DOCKER_CONFIG",
    "DOCKER_CONTEXT",
    "DOCKER_CERT_PATH",
];
const SOURCES_STARTS: &[&str] = &[
    "UV_",
    "PIP_",
    "PIPX_",
    "POETRY_",
    "BUN_",
    "COREPACK_",
    "YARN_",
    "PNPM_",
    "DENO_",
    "CARGO_",
    "RUSTUP_",
    "BUNDLE_",
    "GEM_",
    "MISE_",
    "ASDF_",
    "VOLTA_",
];
const MAX_NAME: usize = 100;

/// The variables of this server that every program may have.
pub fn clean() -> Vec<(OsString, OsString)> {
    std::env::vars_os()
        .filter(|(name, _)| name.to_str().is_some_and(is_passed_on))
        .collect()
}

fn is_passed_on(name: &str) -> bool {
    PASSED_ON.contains(&name)
        || PASSED_ON_STARTS.iter().any(|start| name.starts_with(start))
        || PROXIES.contains(&name.to_ascii_uppercase().as_str())
}

/// The clean environment, with the variables that an agent needs for its own sign-in.
pub fn for_agent(more: &[String]) -> Vec<(OsString, OsString)> {
    let mut variables = clean();
    for name in more {
        if let Some(value) = std::env::var_os(name)
            && !variables.iter().any(|(known, _)| known == OsStr::new(name))
        {
            variables.push((name.into(), value));
        }
    }
    variables
}

/// Checks the names in the file of `--agents`.
pub fn check_passed(name: &str) -> Result<(), String> {
    if !is_name(name) {
        return Err(format!("\"{name}\" is not a name of a variable"));
    }
    if name.to_ascii_uppercase().starts_with("ADE_") {
        return Err(format!("{name} is only for ADE itself"));
    }
    Ok(())
}

/// Checks the name of a variable. The error is for a user or an agent to read.
pub fn check_name(name: &str) -> Result<(), String> {
    if !is_name(name) {
        return Err(
            "A name has only letters without accents, digits and _, does not start with a digit, \
             and has at most 100 characters"
                .to_owned(),
        );
    }
    let big = name.to_ascii_uppercase();
    if REFUSED.contains(&big.as_str())
        || PROXIES.contains(&big.as_str())
        || REFUSED_STARTS.iter().any(|start| big.starts_with(start))
    {
        return Err(format!(
            "{name} can change how programs start or where they connect, so ADE does not set it"
        ));
    }
    Ok(())
}

/// For a program that an app or the web names, with its variables. With one of these, a command that
/// looks harmless would run something else.
pub fn check_with_command(name: &str) -> Result<(), String> {
    check_name(name)?;
    let big = name.to_ascii_uppercase();
    if SOURCES.contains(&big.as_str()) || SOURCES_STARTS.iter().any(|start| big.starts_with(start))
    {
        return Err(format!(
            "{name} can change which program a command gets, so ADE does not set it"
        ));
    }
    Ok(())
}

fn is_name(name: &str) -> bool {
    (1..=MAX_NAME).contains(&name.len())
        && !name.starts_with(|c: char| c.is_ascii_digit())
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_that_change_how_programs_start_should_be_refused() {
        for bad in [
            "",
            "1A",
            "A-B",
            "É",
            "A B",
            "A=B",
            "path",
            "Ld_Preload",
            "DYLD_INSERT_LIBRARIES",
            "git_dir",
            "PYTHONPATH",
            "npm_config_registry",
            "ADE_TOKEN",
            "https_proxy",
            "NO_PROXY",
            "XDG_CONFIG_HOME",
            "SSL_CERT_FILE",
            "makeflags",
            "RUSTC_WRAPPER",
            &"A".repeat(101),
        ] {
            assert!(check_name(bad).is_err(), "{bad}");
        }
        for good in [
            "DATABASE_URL",
            "_x",
            "PORT",
            "lang",
            "PATHS",
            &"A".repeat(100),
        ] {
            assert!(check_name(good).is_ok(), "{good}");
        }
        assert!(check_passed("ade_x").is_err() && check_passed("SOME_API_KEY").is_ok());
    }

    #[test]
    fn only_listed_names_should_be_passed_on() {
        for name in [
            "PATH",
            "LC_ALL",
            "XDG_DATA_HOME",
            "https_proxy",
            "HTTPS_PROXY",
        ] {
            assert!(is_passed_on(name), "{name}");
        }
        for name in [
            "path",
            "DATABASE_URL",
            "ADE_TOKEN",
            "AWS_SECRET_ACCESS_KEY",
            "LC",
        ] {
            assert!(!is_passed_on(name), "{name}");
        }
    }
}
