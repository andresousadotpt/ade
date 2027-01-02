// Writes the licences of ADE and of all that is in its package, except of Electron, which brings its own.
//
//   node scripts/licences.ts
import { execFileSync } from "node:child_process";
import { readdirSync, readFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";

type Part = { name: string; version: string; licence: string; folder: string };

const root = resolve(import.meta.dirname, "..");
const ask = (program: string, words: string[]): unknown => JSON.parse(execFileSync(program, words, { cwd: root, encoding: "utf8", maxBuffer: 256 * 1024 * 1024, stdio: ["ignore", "pipe", "inherit"] }));

/** Only what is in the program: nothing that is for tests, or for another system. */
function rust(): Part[] {
  const host = /^host: (.+)$/m.exec(execFileSync("rustc", ["-vV"], { encoding: "utf8" }))![1]!;
  const known = ask("cargo", ["metadata", "--format-version", "1", "--locked", "--filter-platform", host]) as {
    packages: { id: string; name: string; version: string; license: string | null; manifest_path: string }[];
    resolve: { nodes: { id: string; deps: { pkg: string; dep_kinds: { kind: string | null }[] }[] }[] };
  };
  const nodes = new Map(known.resolve.nodes.map((node) => [node.id, node]));
  const own = known.packages.find(({ name }) => name === "ade-daemon")!.id;
  const found = new Set([own]);
  for (const id of found) {
    for (const { pkg, dep_kinds } of nodes.get(id)!.deps) if (dep_kinds.some(({ kind }) => kind === null)) found.add(pkg);
  }
  found.delete(own);
  return known.packages.filter(({ id }) => found.has(id)).map(({ name, version, license, manifest_path }) => ({ name, version, licence: license ?? "", folder: dirname(manifest_path) }));
}

function javascript(): Part[] {
  const known = ask("pnpm", ["--recursive", "licenses", "list", "--prod", "--json"]) as Record<string, { name: string; versions: string[]; paths: string[] }[]>;
  return Object.entries(known).flatMap(([licence, parts]) => parts.flatMap(({ name, versions, paths }) => paths.map((folder, at) => ({ name, version: versions[at] ?? "", licence, folder }))));
}

/** Two of them often have the same text. */
const numbers = new Map<string, number>();
function numberOf(text: string): number {
  const number = numbers.get(text) ?? numbers.size + 1;
  numbers.set(text, number);
  return number;
}
const isLicence = (file: string) => /^(un)?licen[cs]e|^copying|^copyright|^notice/i.test(file) && !/\.(rs|js|ts|html)$/i.test(file);
const textsIn = (folder: string): string[] => readdirSync(folder, { withFileTypes: true }).flatMap((entry) => {
  const path = join(folder, entry.name);
  if (entry.isDirectory()) return /^licen[cs]es?$/i.test(entry.name) ? textsIn(path) : [];
  return entry.isFile() && isLicence(entry.name) ? [readFileSync(path, "utf8").replace(/\r\n/g, "\n").trim()] : [];
});

const order = (a: Part, b: Part) => (a.name < b.name ? -1 : a.name > b.name ? 1 : a.version < b.version ? -1 : 1);
const line = ({ name, version, licence, folder }: Part) => {
  const texts = textsIn(folder).map((text) => `[${numberOf(text)}]`).join(" ");
  return `  ${name} ${version}: ${licence || "no licence is named"}. ${texts ? `Text ${texts}` : "Its package has no text of it"}`;
};
const own = (name: string, file: string) => `  ${name}. Text [${numberOf(readFileSync(join(root, file), "utf8").trim())}]`;

const lines = [
  "ADE runs coding agents on your own computers. It is under the MIT licence:", "", readFileSync(join(root, "LICENSE"), "utf8").trim(), "",
  "Electron and Chromium have their licences in /opt/ADE: LICENSE and LICENSES.chromium.html.", "",
  "Parts of the app:", own("Lucide, the icons: ISC", "packages/ui/LICENSE-lucide"), own("gitleaks, rules that find keys: MIT", "packages/ui/LICENSE-gitleaks"), ...javascript().sort(order).map(line), "",
  "Parts of the server:", "  The standard library of Rust: MIT OR Apache-2.0. Its texts are at https://github.com/rust-lang/rust", ...rust().sort(order).map(line), "",
  ...[...numbers].flatMap(([text, number]) => ["=".repeat(80), `[${number}]`, "", text, ""]),
];
process.stdout.write(`${lines.join("\n")}\n`);
