//! Made-up content. The same seed always gives the same text.

/// SplitMix64. Written here because a library may change its numbers between versions, and the
/// same seed must always give the same data.
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        Self(seed)
    }

    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// A number from `low` to `high`, both included.
    pub fn range(&mut self, low: usize, high: usize) -> usize {
        low + (self.next() % (high - low + 1) as u64) as usize
    }

    pub fn chance(&mut self, percent: usize) -> bool {
        self.range(1, 100) <= percent
    }

    pub fn pick<'a, T: ?Sized>(&mut self, items: &[&'a T]) -> &'a T {
        items[self.range(0, items.len() - 1)]
    }
}

pub const TITLES: &[&str] = &[
    "Long migration of the tide importer",
    "Fix the flaky harbour login test",
    "Adicionar pesquisa por código postal",
    "Speed up the lighthouse map",
    "検索結果の並び順を直す",
    "Write release notes for 2.4",
    "Move invoices to the new queue 📦",
    "Review the retry logic",
    "Explain the build cache",
    "Dark colours for the settings page",
    "Corrigir acentuação nos relatórios",
    "Split the parser into two crates",
    "Add keyboard shortcuts to the diff",
    "Why does the import use so much memory?",
    "Rename the buoy service",
    "Clean up old feature flags",
    "Make uploads continue after a drop",
    "Check colour contrast on every page",
    "Try a smaller container image 🐳",
    "Draft the on-call guide",
];
pub const PROJECTS: &[&str] = &["harbour", "lumen", "tide-tables", "maré", "paper-kite"];
pub const AGENTS: &[&str] = &["claude", "codex", "opencode"];

const PATHS: &[&str] = &[
    "src/tide/importer.ts",
    "src/tide/parser.rs",
    "src/ui/HarbourMap.tsx",
    "src/ui/estilos/página.css",
    "crates/buoy/src/queue.rs",
    "crates/buoy/src/retry.rs",
    "tests/import_large_file.rs",
    "docs/guia-de-instalação.md",
    "packages/lumen/src/components/navigation/sidebar/SidebarSectionHeader.tsx",
    "scripts/release.sh",
];
const NAMES: &[&str] = &[
    "tide", "buoy", "harbour", "signal", "queue", "retry", "window", "cursor", "batch", "parser",
];
const SENTENCES: &[&str] = &[
    "The importer reads the whole file before it saves the first line.",
    "I moved the check into the queue, so both callers share it.",
    "That test fails only when two workers start in the same millisecond.",
    "Nothing else calls this function, so it is safe to remove.",
    "The cache key did not include the language, which explains the mixed results.",
    "I kept the old name as an alias, because two scripts still use it.",
    "A configuração antiga continua a funcionar, mas já não é necessária.",
    "Não alterei a migração, porque já foi aplicada em produção.",
    "この関数は二回呼ばれるため、結果を保存しておきます。",
    "テストはすべて通りました。次に古い設定を削除します。",
    "All 214 tests pass ✅ and the build is 11 seconds faster 🚀.",
    "The naïve version took 840 ms; the new one takes 35 ms.",
    "Users in a café with weak Wi‑Fi should now see their drafts 👩🏽‍💻.",
];
const REQUESTS: &[&str] = &[
    "Can you find out why the import is slow?",
    "Yes, go ahead.",
    "Please run the tests again and fix whatever fails.",
    "Podes explicar porque é que esta alteração é necessária?",
    "このエラーの原因を調べてください。",
    "Keep the old behaviour behind a flag, and don't touch the public API.",
    "Looks good 👍 Now do the same for the other three screens.",
    "I get this when I open the map on a slow connection. It works after a reload, but the first \
     load shows an empty page for about ten seconds. I'd like a proper message instead.",
];

pub fn request(rng: &mut Rng) -> String {
    let mut text = rng.pick(REQUESTS).to_owned();
    if rng.chance(15) {
        text.push_str("\n\n```\n");
        for _ in 0..rng.range(3, 12) {
            text.push_str(&log_line(rng));
            text.push('\n');
        }
        text.push_str("```");
    }
    text
}

pub fn short_reply(rng: &mut Rng) -> String {
    let mut text = rng.pick(SENTENCES).to_owned();
    if rng.chance(40) {
        text.push(' ');
        text.push_str(rng.pick(SENTENCES));
    }
    text
}

/// A reply in Markdown, with some of: headings, lists, code, a table and a very long line.
pub fn long_reply(rng: &mut Rng) -> String {
    let mut text = format!("{}\n", short_reply(rng));
    for _ in 0..rng.range(2, 5) {
        text.push('\n');
        match rng.range(0, 6) {
            0 => {
                text.push_str(&format!("## What changed in `{}`\n\n", rng.pick(PATHS)));
                text.push_str(&short_reply(rng));
                text.push('\n');
            }
            1 => {
                for _ in 0..rng.range(3, 7) {
                    text.push_str(&format!("- **{}**: ", rng.pick(NAMES)));
                    text.push_str(rng.pick(SENTENCES));
                    text.push('\n');
                }
            }
            2 => {
                for number in 1..=rng.range(3, 6) {
                    text.push_str(&format!("{number}. {}\n", rng.pick(SENTENCES)));
                }
            }
            3 | 4 => {
                text.push_str("```ts\n");
                for _ in 0..rng.range(4, 24) {
                    text.push_str(&code_line(rng));
                    text.push('\n');
                }
                text.push_str("```\n");
            }
            5 => {
                text.push_str("| Step | Before | After |\n| --- | --- | --- |\n");
                for _ in 0..rng.range(2, 5) {
                    let (before, after) = (rng.range(200, 900), rng.range(10, 190));
                    text.push_str(&format!(
                        "| {} | {before} ms | {after} ms |\n",
                        rng.pick(NAMES)
                    ));
                }
            }
            _ => {
                text.push_str("```\n");
                let length = rng.range(1_500, 6_000);
                text.push_str(&long_line(rng, length));
                text.push_str("\n```\n");
            }
        }
    }
    text
}

/// Cuts text into pieces of `low` to `high` characters, as a model would send it.
pub fn pieces(rng: &mut Rng, text: &str, low: usize, high: usize) -> Vec<String> {
    let mut chars = text.chars();
    let mut pieces = Vec::new();
    loop {
        let size = rng.range(low, high);
        let piece: String = chars.by_ref().take(size).collect();
        if piece.is_empty() {
            return pieces;
        }
        pieces.push(piece);
    }
}

pub struct Tool {
    pub verb: &'static str,
    pub target: String,
    pub ok: bool,
    pub result: String,
    pub output: String,
}

pub fn tool(rng: &mut Rng) -> Tool {
    let path = rng.pick(PATHS);
    match rng.range(0, 9) {
        0..=3 => {
            let lines = rng.range(5, 90);
            Tool {
                verb: "Read",
                target: path.to_owned(),
                ok: true,
                result: format!("{lines} lines"),
                output: join_lines(lines, || code_line(rng)),
            }
        }
        4 | 5 => {
            let count = rng.range(4, 60);
            let (patch, added, removed) = file_patch(rng, path, count);
            Tool {
                verb: "Edit",
                target: path.to_owned(),
                ok: true,
                result: format!("+{added} \u{2212}{removed}"),
                output: patch,
            }
        }
        6 => {
            let name = rng.pick(NAMES);
            let matches = rng.range(0, 40);
            Tool {
                verb: "Search",
                target: name.to_owned(),
                ok: true,
                result: format!("{matches} matches"),
                output: join_lines(matches, || {
                    let line = rng.range(1, 900);
                    format!("{}:{line}:{}", rng.pick(PATHS), code_line(rng))
                }),
            }
        }
        _ => {
            let ok = !rng.chance(15);
            // Now and then a very long log or one very long line, as real commands print.
            let output = match rng.range(0, 99) {
                0 => {
                    let lines = rng.range(1_500, 4_000);
                    join_lines(lines, || log_line(rng))
                }
                1..=3 => {
                    let length = rng.range(8_000, 40_000);
                    long_line(rng, length)
                }
                _ => {
                    let lines = rng.range(1, 50);
                    join_lines(lines, || log_line(rng))
                }
            };
            Tool {
                verb: "Run",
                target: rng
                    .pick(&[
                        "cargo test --workspace",
                        "pnpm test -- --run",
                        "git status --short",
                        "rg -n 'maré' src",
                        "./scripts/release.sh --dry-run",
                    ])
                    .to_owned(),
                ok,
                result: if ok { "exit 0" } else { "exit 1" }.to_owned(),
                output,
            }
        }
    }
}

/// The start of an output: at most 400 characters as JavaScript counts them.
pub fn preview(output: &str) -> String {
    let mut units = 0;
    output
        .chars()
        .take_while(|c| {
            units += c.len_utf16();
            units <= 400
        })
        .collect()
}

fn join_lines(count: usize, mut line: impl FnMut() -> String) -> String {
    let mut text = String::new();
    for _ in 0..count {
        text.push_str(&line());
        text.push('\n');
    }
    text
}

fn code_line(rng: &mut Rng) -> String {
    let (a, b, n) = (rng.pick(NAMES), rng.pick(NAMES), rng.range(1, 999));
    match rng.range(0, 11) {
        0 => format!("export function {a}{n}({b}: string): number {{"),
        1 => format!("  const {a}{n} = await {b}.next({n})"),
        2 => format!("  if ({a}.size > {n}) return {b}"),
        3 => format!("  // {}", rng.pick(SENTENCES)),
        4 => "}".to_owned(),
        5 => String::new(),
        6 => format!("  {a}.push({{ id: {n}, name: \"{b}\", ready: true }})"),
        7 => format!("  for (const {a} of {b}s.slice(0, {n})) {{"),
        8 => format!("    throw new Error(`{a} não encontrado: ${{{b}.id}}`)"),
        9 => format!("import {{ {a}, {b} }} from \"../{a}/{b}-{n}\""),
        10 => format!("  const message = \"保存しました {n}\""),
        _ => format!(
            "  return {a}s.filter(({b}) => {b}.updatedAt > {n}).map(({b}) => ({{ ...{b}, {a}: {n} }}))"
        ),
    }
}

fn log_line(rng: &mut Rng) -> String {
    let (name, n, ms) = (rng.pick(NAMES), rng.range(1, 9_999), rng.range(1, 900));
    match rng.range(0, 4) {
        0 => format!("test {name}::keeps_order_{n} ... ok"),
        1 => format!("[{ms:>4} ms] {name}: saved {n} records"),
        2 => format!("warning: unused variable `{name}{n}`"),
        3 => format!(" M {}", rng.pick(PATHS)),
        _ => format!("✓ {name} › aceita códigos com acentuação ({ms} ms)"),
    }
}

/// One line without breaks, like a minified file.
fn long_line(rng: &mut Rng, length: usize) -> String {
    let mut line = String::with_capacity(length + 64);
    while line.len() < length {
        let (a, b, n) = (rng.pick(NAMES), rng.pick(NAMES), rng.range(1, 99_999));
        line.push_str(&format!("{a}{n}=function(e){{return {b}[e]||{n}}},"));
    }
    line
}

/// A unified diff of one file with exactly `total` changed and context lines.
fn file_patch(rng: &mut Rng, path: &str, total: usize) -> (String, usize, usize) {
    let mut patch = format!("diff --git a/{path} b/{path}\n--- a/{path}\n+++ b/{path}\n");
    let (mut added, mut removed) = (0, 0);
    let mut old_line = rng.range(1, 40);
    let mut new_line = old_line;
    let mut left = total;
    while left > 0 {
        let size = rng.range(8, 40).min(left);
        left -= size;
        let (mut body, mut old, mut new) = (String::new(), 0, 0);
        for position in 0..size {
            let context = position < 3 || position + 3 >= size;
            // A hunk must change something, even a short one.
            let forced = size <= 6 && position == size / 2;
            let sign = match rng.range(0, 9) {
                _ if context && !forced => ' ',
                0..=2 if !forced => ' ',
                3..=5 => '-',
                _ => '+',
            };
            old += usize::from(sign != '+');
            new += usize::from(sign != '-');
            removed += usize::from(sign == '-');
            added += usize::from(sign == '+');
            body.push(sign);
            body.push_str(&code_line(rng));
            body.push('\n');
        }
        patch.push_str(&format!("@@ -{old_line},{old} +{new_line},{new} @@\n"));
        patch.push_str(&body);
        let skipped = rng.range(5, 80);
        old_line += old + skipped;
        new_line += new + skipped;
    }
    (patch, added, removed)
}

/// The diff of `GET /diff/bench`: `(path, patch)` of 20 files, 10,000 lines in total.
pub fn bench_diff() -> Vec<(String, String)> {
    let mut rng = Rng::new(10_000);
    (0..20)
        .map(|file| {
            let path = format!("part-{file:02}/{}", PATHS[file % PATHS.len()]);
            let patch = file_patch(&mut rng, &path, 500).0;
            (path, patch)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bench_diff_should_have_10_000_lines_and_correct_hunk_headers() {
        let mut total = 0;
        for (_, patch) in bench_diff() {
            let (mut old, mut new) = (0, 0);
            for line in patch.lines().skip(3) {
                if let Some(header) = line.strip_prefix("@@ -") {
                    assert_eq!((old, new), (0, 0), "the previous hunk has the wrong size");
                    let mut parts = header.split(['+', ' ', ',']).filter(|p| !p.is_empty());
                    let mut number = || parts.next().unwrap().parse::<i32>().unwrap();
                    number();
                    old = number();
                    number();
                    new = number();
                } else {
                    total += 1;
                    old -= i32::from(!line.starts_with('+'));
                    new -= i32::from(!line.starts_with('-'));
                }
            }
            assert_eq!((old, new), (0, 0), "the last hunk has the wrong size");
        }
        assert_eq!(total, 10_000);
    }

    #[test]
    fn preview_should_count_like_javascript() {
        assert_eq!(preview(&"🚀".repeat(300)).chars().count(), 200);
    }
}
