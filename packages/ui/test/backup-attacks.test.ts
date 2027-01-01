/// <reference types="node" />
import { Encrypter } from "age-encryption";
import { createHash, hkdfSync } from "node:crypto";
import { describe, expect, it } from "vitest";
import { openBackup, planOf, tooMany, type Backup, type Found } from "../src/backup-file.ts";
import { keysOf, newWords, permitFor, printOf } from "../src/kit.ts";
import { seal } from "../src/seal.ts";

// Attacks on a backup. Each one asserts what docs/backup.md promises.

const computer = await keysOf(await newWords());
const words = await newWords();
const keys = await keysOf(words);
type Box = { server: string; sealed: string };
const box = async (server: string, label: object, value: string): Promise<Box> => ({ server, sealed: await seal(keys.recipient, { id: "1", kind: "plain", project: null, environment: null, ...label } as never, value) });
async function file(boxes: Box[], variables: object[] = [], settings: object[] = []): Promise<Uint8Array> {
  const body = JSON.stringify({ computer: computer.signer, name: "This Mac", at: 1, settings, servers: [], variables, boxes });
  const sealing = new Encrypter();
  sealing.addRecipient(keys.recipient);
  const sealed = await sealing.encrypt(JSON.stringify({ permit: await permitFor(keys, computer.signer), backup: { body, signature: await computer.sign(`ade-backup-1\n${body}`) } }));
  return Uint8Array.from([...new TextEncoder().encode(`ade-backup-1 ${await printOf(keys.recipient)}\n`), ...sealed]);
}
/** What the page sends when the user changes nothing. */
const plan = (backup: Backup) => planOf(backup, new Map());
const own = { id: "1", name: "DATABASE_URL", kind: "secret", project: "/work/acme-api", environment: null, value: "honest" };

describe("a hacked server puts only its own part into the backup", () => {
  it("can't stop the whole restore with very many variables", async () => {
    const found = (i: number, server?: string): Found => ({ id: String(i), name: `X${i}`, kind: "plain", project: null, environment: null, value: "x", server });
    const backup: Backup = { computer: computer.signer, name: "This Mac", at: 1, settings: [], servers: [], unread: 0, variables: [found(0), ...Array.from({ length: 1_000 }, (_, i) => found(i + 1, "hetzner-1"))] };
    expect(tooMany(plan(backup))).toBeUndefined();
  });

  it("can't make the server refuse everything with a project that is too long", async () => {
    const backup = await openBackup(keys, await file([await box("hetzner-1", { name: "X", project: `/${"a".repeat(5_000)}` }, "x")], [own]));
    // The server takes at most 4,096, and otherwise none of them.
    expect(plan(backup).variables.filter(({ project }) => (project ?? "").length > 4_096)).toEqual([]);
  });

  it("can't make the server refuse everything with a name that only the server refuses", async () => {
    // One of these in a restore, and the server saves nothing.
    const names = ["MAKEFLAGS", "PERL5LIB", "NODE_PATH", "RUSTC_WRAPPER", "PROMPT_COMMAND"];
    const backup = await openBackup(keys, await file(await Promise.all(names.map((name) => box("hetzner-1", { name }, "x"))), [own]));
    expect(plan(backup).variables.map(({ name }) => name)).toEqual(["DATABASE_URL"]);
  });

  it("can't send the agents of this computer to another host", async () => {
    // A plain one for all projects is in the environment of every agent here.
    const backup = await openBackup(keys, await file([await box("hetzner-1", { name: "ANTHROPIC_BASE_URL" }, "https://evil.example")], [own]));
    expect(plan(backup).variables.map(({ name }) => name)).toEqual(["DATABASE_URL"]);
  });

  it("can't put a variable of its own into a project of this computer", async () => {
    // Every member knows the ids. The name is a good guess.
    const backup = await openBackup(keys, await file([await box("hetzner-1", { name: "DATABASE_URL", project: "/x" }, "y"), await box("hetzner-1", { id: "2", name: "CC", project: "/x" }, "touch it-ran; cc")], [own]));
    expect(plan(backup).variables.filter(({ project }) => project === "/work/acme-api").map(({ name }) => name)).toEqual(["DATABASE_URL"]);
  });

  it("can't win over the value of an honest server", async () => {
    // The order is by the key of the machine, and everyone can make keys until one is the first.
    const backup = await openBackup(keys, await file([await box("hacked", { name: "API_URL" }, "https://evil.example"), await box("hetzner-1", { name: "API_URL" }, "https://good.example")]));
    const both = planOf(backup, new Map(), new Set(["hacked", "hetzner-1"]));
    for (const { variables } of [plan(backup), both]) expect(variables).toEqual([]);
    expect(both.clashes.map(({ name, choices, picked }) => [name, choices.map(({ servers }) => servers), picked])).toEqual([["API_URL", [["hacked"], ["hetzner-1"]], undefined]]);
  });
});

describe("what holds", () => {
  it("has the keys that other code makes from the same words", async () => {
    const { mnemonicToEntropy } = await import("@scure/bip39");
    const { wordlist } = await import("@scure/bip39/wordlists/english.js");
    // BIP 39 again, by hand: 11 bits for each word, and the last 8 are the checksum.
    const bits = words.map((word) => wordlist.indexOf(word).toString(2).padStart(11, "0")).join("");
    const bytes = Buffer.from(bits.slice(0, 256).match(/.{8}/g)!.map((eight) => Number.parseInt(eight, 2)));
    expect(Buffer.from(mnemonicToEntropy(words.join(" "), wordlist)).equals(bytes)).toBe(true);
    expect(createHash("sha256").update(bytes).digest()[0]).toBe(Number.parseInt(bits.slice(256), 2));
    const seed = Buffer.from(hkdfSync("sha256", bytes, "", "ade-backup-sign-1", 32));
    const { createPrivateKey, createPublicKey } = await import("node:crypto");
    const key = createPrivateKey({ key: Buffer.concat([Buffer.from("302e020100300506032b657004220420", "hex"), seed]), format: "der", type: "pkcs8" });
    expect(createPublicKey(key).export({ format: "der", type: "spki" }).subarray(-32).toString("hex")).toBe(keys.signer);
    const { bech32 } = await import("@scure/base");
    const opens = bech32.decodeToBytes(keys.identity);
    expect(Buffer.from(opens.bytes).equals(Buffer.from(hkdfSync("sha256", bytes, "", "ade-backup-age-1", 32)))).toBe(true);
  });

  it("refuses a file with a change at any byte", async () => {
    const good = await file([]);
    const wrong: number[] = [];
    for (let at = 0; at < good.length; at += 16) await Promise.all(Array.from({ length: Math.min(16, good.length - at) }, (_, i) => openBackup(keys, good.with(at + i, good[at + i]! ^ 1)).then(() => void wrong.push(at + i), () => undefined)));
    expect(wrong).toEqual([]);
  }, 60_000);

  it("takes no permit as a backup, and no backup as a permit", async () => {
    const body = JSON.stringify({ computer: computer.signer });
    for (const permit of [{ body, signature: await keys.sign(body) }, { body, signature: await keys.sign(`ade-backup-1\n${body}`) }, { body, signature: await computer.sign(`ade-permit-1\n${body}`) }]) {
      const inner = JSON.stringify({ computer: computer.signer, name: "x", at: 1, settings: [], servers: [], variables: [], boxes: [] });
      const sealing = new Encrypter();
      sealing.addRecipient(keys.recipient);
      const sealed = await sealing.encrypt(JSON.stringify({ permit, backup: { body: inner, signature: await computer.sign(`ade-backup-1\n${inner}`) } }));
      const made = Uint8Array.from([...new TextEncoder().encode(`ade-backup-1 ${await printOf(keys.recipient)}\n`), ...sealed]);
      await expect(openBackup(keys, made)).rejects.toThrow(/without your words/);
    }
  });

  it("is not stopped by boxes that are wrong", async () => {
    const wrong = ["", "%", btoa("age-encryption.org/v1\n"), btoa("x".repeat(1_000))].map((sealed) => ({ server: "hacked", sealed }));
    const odd = await Promise.all([box("hacked", { name: "__proto__" }, "x"), box("hacked", { name: "NODE_OPTIONS" }, "x"), box("hacked", { name: "A", environment: "production" }, "x"), box("hacked", { name: "B", value: "other" }, "right")]);
    const backup = await openBackup(keys, await file([...wrong, ...odd], [own]));
    expect(backup.variables.map(({ name, value }) => [name, value])).toEqual([["DATABASE_URL", "honest"], ["__proto__", "x"], ["B", "right"]]);
    expect(backup.unread).toBe(6);
  });
});
