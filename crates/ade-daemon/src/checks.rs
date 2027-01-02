//! Which commands of a turn were checks, and whether they passed. `docs/chat.md` is the contract.
//!
//! Only an exit code counts, and only when it is the one of the check. The code of
//! `pnpm test | tail` belongs to `tail`, so nobody knows whether the tests passed.

use serde::{Deserialize, Serialize};

use crate::describe::shorten;

/// For one turn. The last ones are kept.
const MAX_CHECKS: usize = 20;
const MAX_COMMAND: usize = 200;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Tests,
    Types,
    Lint,
    Build,
    /// A script with a name such as `check`, which can do anything of this.
    Check,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Passed,
    Failed,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Check {
    /// The index of its row.
    pub row: i64,
    pub kinds: Vec<Kind>,
    pub command: String,
    pub state: State,
    pub exit_code: Option<i64>,
    /// The agent changed a file after it.
    pub changed_since: bool,
}

/// Collects the checks of a turn, row after row.
#[derive(Default)]
pub struct Checks(Vec<(String, Check)>);

/// What a shell says when a program can't run, or isn't there. Then no check ran.
const NOT_A_PROGRAM: i64 = 126;
const NOT_FOUND: i64 = 127;

impl Checks {
    /// `exit_code` is the one of the whole command, when the program of the agent said it.
    pub fn ran(&mut self, row: i64, command: &str, exit_code: Option<i64>) {
        let Some(found) = find(command) else { return };
        let state = match exit_code {
            Some(0) if found.passes => State::Passed,
            Some(NOT_A_PROGRAM | NOT_FOUND) => State::Unknown,
            Some(code) if code != 0 && found.fails => State::Failed,
            _ => State::Unknown,
        };
        // The last one counts.
        self.0.retain(|(key, _)| *key != found.key);
        let check = Check {
            row,
            kinds: found.kinds,
            command: found.command,
            state,
            exit_code,
            changed_since: false,
        };
        self.0.push((found.key, check));
    }

    pub fn file_changed(&mut self) {
        for (_, check) in &mut self.0 {
            check.changed_since = true;
        }
    }

    pub fn into_list(self) -> Vec<Check> {
        let old = self.0.len().saturating_sub(MAX_CHECKS);
        let mut checks: Vec<_> = self
            .0
            .into_iter()
            .skip(old)
            .map(|(_, check)| check)
            .collect();
        for check in &mut checks {
            check.command = shorten(std::mem::take(&mut check.command), MAX_COMMAND);
        }
        checks
    }
}

/// What the exit code of one command says about the checks in it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Judge {
    pub kinds: Vec<Kind>,
    /// The exit code 0 says that all of them passed.
    pub passes: bool,
    /// Another one says that one of them failed.
    pub fails: bool,
}

/// Nothing when it is no check.
pub fn judge(command: &str) -> Option<Judge> {
    find(command).map(|found| Judge {
        kinds: found.kinds,
        passes: found.passes,
        fails: found.fails,
    })
}

struct Found {
    kinds: Vec<Kind>,
    command: String,
    /// The command up to its last check. `pnpm test` and `pnpm test | tail` are the same check.
    key: String,
    /// The exit code 0 says that all checks passed.
    passes: bool,
    /// Another exit code says that one of them failed.
    fails: bool,
}

/// What stands between two commands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Link {
    And,
    Or,
    Pipe,
    /// `;`, `&` or a new line.
    Next,
}

struct Part {
    words: Vec<String>,
    /// How the part before it leads here.
    link: Link,
}

fn find(command: &str) -> Option<Found> {
    let command = command.trim().trim_matches('`');
    let Shell { parts, unclear } = read(command);
    let kinds: Vec<_> = parts.iter().map(|part| kind_of(&part.words)).collect();
    let first = kinds.iter().position(Option::is_some)?;
    let last = kinds.iter().rposition(Option::is_some)?;

    // After the first check, each command must need the one before it. Then the code of the last
    // one speaks for all.
    let only_and = parts[first + 1..].iter().all(|part| part.link == Link::And);
    // With `a || test`, the test may not have run.
    let must_run = parts[..=first].iter().all(|part| part.link != Link::Or);
    // In `a && test && b`, the one that failed can be another one. A way into a folder is fine.
    let small = |words: &Vec<String>| {
        let name = words.first().map(String::as_str);
        words.is_empty()
            || matches!(
                name,
                Some("cd" | "export" | "set" | "source" | "." | "echo")
            )
    };
    let only_checks = parts
        .iter()
        .zip(&kinds)
        .all(|(part, kind)| kind.is_some() || small(&part.words));

    let mut kinds: Vec<_> = kinds.into_iter().flatten().collect();
    kinds.sort_unstable();
    kinds.dedup();
    // The shell can end before the check, or not run it.
    let unclear = unclear
        || parts[..last]
            .iter()
            .any(|part| kind_of(&part.words).is_none() && can_end(&part.words));
    Some(Found {
        kinds,
        command: one_line(&parts),
        key: one_line(&parts[..=last]),
        passes: !unclear && only_and && must_run,
        fails: !unclear && only_and && only_checks,
    })
}

/// A command of the shell after which the rest may not run, or the exit code says something else.
fn can_end(words: &[String]) -> bool {
    match words.first().map(String::as_str) {
        Some("exit" | "return" | "exec" | "trap" | "eval" | "kill") => true,
        // `set -euo pipefail` only makes it more strict. `set -n` runs nothing.
        Some("set") => words[1..].iter().any(|word| {
            let strict = |letters: &str| letters.chars().all(|c| "euxo".contains(c));
            word != "pipefail" && !word.strip_prefix('-').is_some_and(strict)
        }),
        _ => false,
    }
}

fn one_line(parts: &[Part]) -> String {
    let mut line = String::new();
    for part in parts {
        if !line.is_empty() {
            line.push_str(match part.link {
                Link::And => " && ",
                Link::Or => " || ",
                Link::Pipe => " | ",
                Link::Next => "; ",
            });
        }
        line.push_str(&part.words.join(" "));
    }
    line
}

struct Shell {
    parts: Vec<Part>,
    /// There is more in it than this reads, so the exit code can belong to anything.
    unclear: bool,
}

/// Reads as much of the language of a shell as it takes to find the commands in a line.
fn read(command: &str) -> Shell {
    let mut shell = Shell {
        parts: Vec::new(),
        unclear: false,
    };
    let mut words = Vec::new();
    let mut word = String::new();
    let mut link = Link::Next;
    let mut quote = None;
    let mut chars = command.chars().peekable();
    let end_word = |word: &mut String, words: &mut Vec<String>| {
        if !word.is_empty() {
            words.push(std::mem::take(word));
        }
    };
    while let Some(c) = chars.next() {
        if let Some(open) = quote {
            if c == open {
                quote = None;
            } else if open == '"'
                && matches!(c, '`' | '$')
                && (c == '`' || chars.peek() == Some(&'('))
            {
                shell.unclear = true;
            }
            word.push(c);
            continue;
        }
        let next = match c {
            '\'' | '"' => {
                quote = Some(c);
                word.push(c);
                continue;
            }
            '\\' => {
                match chars.next() {
                    Some('\n') | None => {}
                    Some(c) => word.extend(['\\', c]),
                }
                continue;
            }
            '(' | ')' | '{' | '}' | '`' | '!' => {
                // A part of a word, such as `a{b,c}`, is unclear as well. That only hides a result.
                shell.unclear = true;
                word.push(c);
                continue;
            }
            '#' if word.is_empty() => {
                while chars.next_if(|c| *c != '\n').is_some() {}
                continue;
            }
            '>' | '<' => {
                // `2>&1` and `> file` are not for the command. `<<` brings text that is no command.
                if word.chars().all(|c| c.is_ascii_digit() || c == '&') {
                    word.clear();
                }
                end_word(&mut word, &mut words);
                if chars.next_if_eq(&c).is_some() && c == '<' {
                    shell.unclear = true;
                    break;
                }
                chars.next_if_eq(&'&');
                while chars.next_if(|c| *c == ' ').is_some() {}
                while chars
                    .next_if(|c| !c.is_whitespace() && !";|&".contains(*c))
                    .is_some()
                {}
                continue;
            }
            '&' if chars.next_if_eq(&'&').is_some() => Link::And,
            '&' if chars.peek() == Some(&'>') => {
                word.push(c);
                continue;
            }
            // It goes on in the background, so its end is not known.
            '&' => {
                shell.unclear = true;
                Link::Next
            }
            '|' if chars.next_if_eq(&'|').is_some() => Link::Or,
            '|' => {
                chars.next_if_eq(&'&');
                Link::Pipe
            }
            ';' | '\n' => Link::Next,
            c if c.is_whitespace() => {
                end_word(&mut word, &mut words);
                continue;
            }
            c => {
                word.push(c);
                continue;
            }
        };
        end_word(&mut word, &mut words);
        // A line can end after `&&`, and there can be empty lines.
        if !words.is_empty() {
            shell.parts.push(Part {
                words: std::mem::take(&mut words),
                link,
            });
            link = next;
        } else if next != Link::Next {
            link = next;
        }
    }
    end_word(&mut word, &mut words);
    if !words.is_empty() {
        shell.parts.push(Part { words, link });
    }
    // An open quote, or a word of the language such as `if`.
    shell.unclear |= quote.is_some()
        || shell.parts.iter().any(|part| {
            matches!(
                part.words[0].as_str(),
                "if" | "then" | "else" | "fi" | "for" | "while" | "until" | "do" | "done" | "case"
            )
        });
    shell
}

/// Commands that run another one.
const BEFORE: [&str; 12] = [
    "time", "nice", "env", "exec", "command", "sudo", "npx", "bunx", "pnpx", "dotenv", "xvfb-run",
    "nohup",
];

fn kind_of(words: &[String]) -> Option<Kind> {
    let mut words: Vec<&str> = words
        .iter()
        .map(|word| word.trim_matches(['"', '\'']))
        .collect();
    let asks = [
        "--help",
        "-h",
        "--version",
        "--list",
        "--listTests",
        "--collect-only",
    ];
    if words.iter().any(|word| asks.contains(word)) {
        return None;
    }
    // Each round takes at least one word away.
    loop {
        let (&program, rest) = words.split_first()?;
        let is_setting = |word: &str| {
            let name = word.split_once('=').map(|(name, _)| name);
            name.is_some_and(|name| {
                !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
            })
        };
        if is_setting(program) {
            words.remove(0);
            continue;
        }
        let name = program.rsplit('/').next().unwrap_or(program);
        let options = rest.iter().take_while(|word| word.starts_with('-')).count();
        let first = rest.get(options).copied().unwrap_or_default();
        match name {
            _ if BEFORE.contains(&name) => {
                words.drain(..=options);
                continue;
            }
            "timeout" => {
                // Its options, and the time.
                let end = (2 + options).min(words.len());
                words.drain(..end);
                continue;
            }
            "uv" | "poetry" | "pipenv" | "hatch" | "rye" | "pdm" if first == "run" => {
                words.drain(..2 + options);
                continue;
            }
            "bundle" | "mise" | "direnv" if first == "exec" => {
                words.drain(..2 + options);
                continue;
            }
            "npm" | "pnpm" | "yarn" | "bun" | "deno" | "turbo" | "nx" | "lerna" => {
                return script(rest);
            }
            "make" | "just" | "task" | "gradle" | "gradlew" | "mvn" | "mvnw" | "rake" | "ant"
            | "ninja" | "grunt" | "gulp" => {
                return targets(rest);
            }
            "python" | "python3" | "py" => {
                let at = rest.iter().position(|word| *word == "-m")?;
                words.drain(..at + 2);
                if words.first() == Some(&"unittest") {
                    return Some(Kind::Tests);
                }
                continue;
            }
            "node" if rest.contains(&"--test") => return Some(Kind::Tests),
            "sh" | "bash" | "zsh" | "node" | "tsx" | "ts-node" if !first.is_empty() => {
                return file(first);
            }
            _ => return program_kind(name, first, rest).or_else(|| file(program)),
        }
    }
}

/// A script of a package: `pnpm --filter web test:unit`, `npm run lint`, `bun test`.
fn script(words: &[&str]) -> Option<Kind> {
    let mut words = words.iter().copied();
    while let Some(word) = words.next() {
        match word {
            "--filter" | "-F" | "-C" | "--dir" | "--cwd" | "--prefix" | "-w" | "--workspace"
            | "workspace" => {
                words.next();
            }
            "run" | "run-script" | "task" | "r" => {}
            "exec" | "dlx" | "x" => {
                let rest: Vec<_> = words.map(str::to_owned).collect();
                let options = rest.iter().take_while(|word| word.starts_with('-')).count();
                return kind_of(&rest[options..]);
            }
            _ if word.starts_with('-') => {}
            // `pnpm vitest` runs a program, and `pnpm test` a script.
            _ => {
                let rest: Vec<_> = words.collect();
                let first = rest.first().copied().unwrap_or_default();
                return program_kind(word, first, &rest).or_else(|| named(word));
            }
        }
    }
    None
}

/// The targets of `make` and the like. The first one that is a check says what it is.
fn targets(words: &[&str]) -> Option<Kind> {
    let names = words.iter().filter(|word| !word.starts_with('-'));
    names.copied().find_map(named)
}

/// A script in a file, such as `scripts/check.sh`.
fn file(path: &str) -> Option<Kind> {
    let (_, name) = path.rsplit_once('/').unwrap_or(("", path));
    let (name, ending) = name.rsplit_once('.')?;
    matches!(ending, "sh" | "bash" | "js" | "mjs" | "ts" | "py")
        .then(|| named(name))
        .flatten()
}

/// What a name such as `test:unit`, `type-check` or `assembleDebug` says.
fn named(name: &str) -> Option<Kind> {
    let name = name.to_ascii_lowercase();
    let mut words = name.split(|c: char| !c.is_ascii_alphanumeric());
    let has = |wanted: &[&str]| words.clone().any(|word| wanted.contains(&word));
    if name.contains("typecheck")
        || name.contains("type-check")
        || name.contains("check-types")
        || has(&["types", "tsc"])
    {
        return Some(Kind::Types);
    }
    if has(&[
        "test",
        "tests",
        "e2e",
        "spec",
        "specs",
        "unittest",
        "vitest",
        "jest",
        "pytest",
        "integrationtest",
    ]) {
        return Some(Kind::Tests);
    }
    if has(&["lint", "eslint", "clippy"]) || name == "format:check" || name == "fmt-check" {
        return Some(Kind::Lint);
    }
    if words
        .clone()
        .any(|word| matches!(word, "build" | "compile" | "assemble" | "package"))
    {
        return Some(Kind::Build);
    }
    words
        .any(|word| matches!(word, "check" | "checks" | "verify" | "validate"))
        .then_some(Kind::Check)
}

fn program_kind(name: &str, first: &str, rest: &[&str]) -> Option<Kind> {
    let has = |wanted: &[&str]| rest.iter().any(|word| wanted.contains(word));
    // Without one of these, a formatter changes the files.
    let only_looks = has(&[
        "--check",
        "-c",
        "--diff",
        "-l",
        "--list-different",
        "--dry-run",
    ]);
    Some(match (name, first) {
        (
            "vitest" | "jest" | "mocha" | "ava" | "tap" | "pytest" | "tox" | "nox" | "nose2"
            | "rspec" | "phpunit" | "pest" | "ctest" | "bats" | "karma",
            _,
        ) => Kind::Tests,
        ("playwright", "test") | ("cypress", "run") => Kind::Tests,
        (
            "cargo" | "go" | "dotnet" | "swift" | "mix" | "flutter" | "dart" | "bazel" | "deno"
            | "zig" | "forge" | "stack" | "cabal" | "sbt",
            "test",
        ) => Kind::Tests,
        ("cargo", "nextest" | "t") => Kind::Tests,
        ("xcodebuild", _) if has(&["test"]) => Kind::Tests,
        (
            "tsc" | "vue-tsc" | "svelte-check" | "mypy" | "pyright" | "basedpyright" | "pyre"
            | "ty",
            _,
        ) => Kind::Types,
        ("cargo" | "deno", "check") => Kind::Types,
        (
            "eslint" | "oxlint" | "stylelint" | "flake8" | "pylint" | "golangci-lint"
            | "shellcheck" | "rubocop" | "ktlint" | "detekt" | "hadolint" | "markdownlint"
            | "yamllint" | "staticcheck",
            _,
        ) => Kind::Lint,
        ("cargo", "clippy")
        | ("go", "vet")
        | ("deno", "lint")
        | ("flutter" | "dart", "analyze")
        | ("next", "lint") => Kind::Lint,
        ("biome", "check" | "lint" | "ci") => Kind::Lint,
        ("ruff", "check") => Kind::Lint,
        ("ruff", "format")
        | ("cargo", "fmt")
        | ("prettier" | "black" | "isort" | "rustfmt" | "gofmt" | "oxfmt", _)
            if only_looks =>
        {
            Kind::Lint
        }
        (
            "cargo" | "go" | "dotnet" | "swift" | "flutter" | "bazel" | "zig" | "forge" | "stack"
            | "cabal" | "vite" | "next" | "nuxt" | "astro" | "ng",
            "build",
        ) => Kind::Build,
        ("cargo", "b") => Kind::Build,
        ("webpack" | "rollup" | "esbuild" | "xcodebuild", _) => Kind::Build,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(command: &str, code: i64) -> State {
        let mut checks = Checks::default();
        checks.ran(0, command, Some(code));
        let list = checks.into_list();
        assert_eq!(list.len(), 1, "{command}");
        list[0].state
    }

    #[test]
    fn a_shell_that_ends_before_the_check_should_say_nothing() {
        for command in [
            "exit 0; pnpm test",
            "exit && pnpm test",
            "exec true; pnpm test",
            "trap 'exit 0' EXIT; pnpm test",
            "set -n; pnpm test",
        ] {
            assert_eq!(state(command, 0), State::Unknown, "{command}");
        }
    }

    #[test]
    fn checks_should_be_known_by_their_command() {
        use Kind::{Build, Check, Lint, Tests, Types};
        for (command, kind) in [
            ("pnpm test", Tests),
            ("npm run test:unit -- --run", Tests),
            ("pnpm --filter web exec vitest run", Tests),
            ("yarn workspace web test", Tests),
            ("npx --yes jest src/a.test.ts", Tests),
            ("CI=1 timeout 60 pnpm vitest run", Tests),
            ("cd web && ../node_modules/.bin/vitest run 2>&1", Tests),
            ("cargo test --all", Tests),
            ("go test ./...", Tests),
            ("python3 -m pytest -q", Tests),
            ("uv run pytest", Tests),
            ("python -m unittest", Tests),
            ("node --test test/", Tests),
            ("./gradlew test", Tests),
            ("bundle exec rspec", Tests),
            ("npx playwright test", Tests),
            ("pnpm typecheck", Types),
            ("npx tsc --noEmit", Types),
            ("cargo check", Types),
            ("uv run mypy .", Types),
            ("npm run lint", Lint),
            ("eslint . --max-warnings 0", Lint),
            ("cargo clippy --all-targets", Lint),
            ("cargo fmt --check", Lint),
            ("prettier --check .", Lint),
            ("pnpm build", Build),
            ("cargo build --release", Build),
            ("make build", Build),
            ("scripts/check.sh smoke", Check),
            ("bash scripts/check.sh", Check),
            ("make check", Check),
            ("`pnpm test`", Tests),
        ] {
            let found = find(command).unwrap_or_else(|| panic!("{command}"));
            assert_eq!(found.kinds, [kind], "{command}");
            assert!(found.passes && found.fails, "{command}");
        }
        let both = find("pnpm lint && pnpm test").unwrap();
        assert_eq!(both.kinds, [Tests, Lint]);
    }

    #[test]
    fn other_commands_should_be_no_checks() {
        for command in [
            "",
            "ls test",
            "cat src/test.rs",
            "grep -rn 'pnpm test' .",
            "echo \"run; pnpm test\"",
            "git commit -m 'fix: pnpm test && pnpm build'",
            "git checkout test",
            "pnpm install",
            "pnpm add -D vitest",
            "npm ci",
            "pnpm vitest --help",
            "cargo test -- --list",
            "cargo run",
            "cargo fmt",
            "prettier --write .",
            "mkdir build",
            "rm -rf build",
            "# pnpm test",
            "cat > run.sh <<'EOF'\npnpm test\nEOF",
            "timeout",
            "env",
            "python -m",
            "'",
        ] {
            assert!(find(command).is_none(), "{command}");
        }
    }

    #[test]
    fn only_the_exit_code_of_the_check_should_count() {
        use State::{Failed, Passed, Unknown};
        for (command, zero, other) in [
            ("pnpm test", Passed, Failed),
            ("cd web && pnpm test > log.txt 2>&1", Passed, Failed),
            ("pnpm lint && pnpm test", Passed, Failed),
            ("pnpm test && echo done", Passed, Failed),
            // The install can be what went wrong.
            ("pnpm install && pnpm test", Passed, Unknown),
            ("pnpm test && git push", Passed, Unknown),
            ("git status; pnpm test", Passed, Unknown),
            ("pnpm test | tail -20", Unknown, Unknown),
            ("pnpm test 2>&1 | tee log", Unknown, Unknown),
            ("pnpm test |& tail", Unknown, Unknown),
            ("pnpm test || true", Unknown, Unknown),
            ("pnpm test; echo $?", Unknown, Unknown),
            ("pnpm test\necho done", Unknown, Unknown),
            ("pnpm lint; pnpm test", Unknown, Unknown),
            ("test -f x || pnpm test", Unknown, Unknown),
            ("pnpm test &", Unknown, Unknown),
            ("! pnpm test", Unknown, Unknown),
            ("(pnpm test)", Unknown, Unknown),
            ("if pnpm test; then echo yes; fi", Unknown, Unknown),
            ("pnpm test \"$(date)\"", Unknown, Unknown),
            ("pnpm test 'open", Unknown, Unknown),
        ] {
            if let Some(found) = find(command) {
                assert!(!found.kinds.is_empty());
                assert_eq!(state(command, 0), zero, "{command}");
                assert_eq!(state(command, 1), other, "{command}");
            } else {
                // Not seen as a check at all is fine when nothing could be said about it.
                assert_eq!((zero, other), (Unknown, Unknown), "{command}");
            }
        }
        let mut checks = Checks::default();
        checks.ran(3, "pnpm test", None);
        assert_eq!(checks.into_list()[0].state, Unknown);
    }

    #[test]
    fn the_last_run_of_a_check_should_count() {
        let mut checks = Checks::default();
        checks.ran(1, "pnpm test", Some(1));
        checks.ran(2, "pnpm build", Some(0));
        checks.file_changed();
        checks.ran(4, "pnpm  test 2>&1", Some(0));
        checks.ran(5, "ls", Some(0));
        let list = checks.into_list();
        let short: Vec<_> = list
            .iter()
            .map(|check| (check.row, &*check.command, check.state, check.changed_since))
            .collect();
        assert_eq!(
            short,
            [
                (2, "pnpm build", State::Passed, true),
                (4, "pnpm test", State::Passed, false)
            ]
        );

        let mut checks = Checks::default();
        checks.ran(1, "pnpm test", Some(0));
        checks.ran(2, "pnpm test | tail", Some(0));
        let list = checks.into_list();
        assert_eq!((list.len(), list[0].state), (1, State::Unknown));
        assert_eq!(list[0].command, "pnpm test | tail");

        let mut checks = Checks::default();
        for row in 0..30 {
            checks.ran(row, &format!("pytest {row}"), Some(0));
        }
        let list = checks.into_list();
        assert_eq!((list.len(), list[0].row), (MAX_CHECKS, 10));
        assert!(Checks::default().into_list().is_empty());
    }
}
