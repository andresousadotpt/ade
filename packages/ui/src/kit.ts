import type { Signed } from "@ade/client";

// The recovery kit: 24 words, and the keys that come out of them. Only the page has these, and it never saves them.
// docs/backup.md is the contract.

const COUNT = 24;
const LINE = "ade-backup-1";
const PERMIT = "ade-permit-1\n";

export type Keys = {
  /** Seals. The server gets this one. */
  recipient: string;
  /** Opens. */
  identity: string;
  /** Says which computers may make backups for the words. */
  signer: string;
  sign: (text: string) => Promise<string>;
};

const utf8 = (text: string) => new TextEncoder().encode(text) as Uint8Array<ArrayBuffer>;
const hex = (bytes: ArrayBuffer | Uint8Array): string => [...new Uint8Array(bytes)].map((byte) => byte.toString(16).padStart(2, "0")).join("");
const fromHex = (text: string): Uint8Array<ArrayBuffer> => Uint8Array.from(text.match(/../g) ?? [], (two) => Number.parseInt(two, 16));

// Only who makes or restores a backup needs the code and the list of words.
const book = async () => {
  const [code, { wordlist }] = await Promise.all([import("@scure/bip39"), import("@scure/bip39/wordlists/english.js")]);
  return { ...code, wordlist };
};

export async function newWords(): Promise<string[]> {
  const { entropyToMnemonic, wordlist } = await book();
  return entropyToMnemonic(crypto.getRandomValues(new Uint8Array(32)), wordlist).split(" ");
}

/** What the user typed or pasted, also with numbers, commas and capitals. The problem says what to look at. */
export async function readWords(typed: string): Promise<{ words: string[] } | { problem: string }> {
  const { validateMnemonic, wordlist } = await book();
  const words = typed.normalize("NFKD").toLowerCase().split(/[^\p{L}\p{M}]+/u).filter(Boolean);
  if (words.length === 0) return { problem: "Type the 24 words" };
  const wrong = words.findIndex((word) => !wordlist.includes(word));
  if (wrong >= 0) return { problem: `Word ${wrong + 1} is not in the list of words. Look at how it is written` };
  if (words.length !== COUNT) return { problem: `These are ${words.length === 1 ? "1 word" : `${words.length} words`}, and a kit has ${COUNT}` };
  return validateMnemonic(words.join(" "), wordlist) ? { words } : { problem: "These words don't belong together. One is wrong, or the order is" };
}

/** The same key as a file with only the 32 bytes in it. The browser wants it this way. */
const PKCS8 = fromHex("302e020100300506032b657004220420");

export async function keysOf(words: string[]): Promise<Keys> {
  const [{ mnemonicToEntropy, wordlist }, { bech32 }, { identityToRecipient }] = await Promise.all([book(), import("@scure/base"), import("age-encryption")]);
  const start = await crypto.subtle.importKey("raw", mnemonicToEntropy(words.join(" "), wordlist), "HKDF", false, ["deriveBits"]);
  const derive = async (info: string) => new Uint8Array(await crypto.subtle.deriveBits({ name: "HKDF", hash: "SHA-256", salt: new Uint8Array(), info: utf8(info) }, start, 256));
  const identity = bech32.encodeFromBytes("AGE-SECRET-KEY-PQ-", await derive("ade-backup-age-1")).toUpperCase();
  const seed = await derive("ade-backup-sign-1");
  const key = await crypto.subtle.importKey("pkcs8", Uint8Array.from([...PKCS8, ...seed]), "Ed25519", true, ["sign"]);
  const { x } = await crypto.subtle.exportKey("jwk", key);
  return {
    identity, recipient: await identityToRecipient(identity), signer: hex(fromBase64(x!.replaceAll("-", "+").replaceAll("_", "/"))),
    sign: async (text) => hex(await crypto.subtle.sign("Ed25519", key, utf8(text))),
  };
}

/** Lets one computer make backups for these words. `computer` is the key that signs them. */
export async function permitFor(keys: Keys, computer: string): Promise<Signed> {
  const body = JSON.stringify({ computer });
  return { body, signature: await keys.sign(PERMIT + body) };
}

export const fromBase64 = (text: string): Uint8Array<ArrayBuffer> => Uint8Array.from(atob(text), (character) => character.charCodeAt(0));

/** What a file begins with, to know whose words open it. */
export const printOf = async (recipient: string): Promise<string> => hex(await crypto.subtle.digest("SHA-256", utf8(recipient))).slice(0, 16);

const isRight = async (signer: string, what: string, { body, signature }: Signed): Promise<boolean> => {
  if (!/^[0-9a-f]{64}$/.test(signer) || !/^[0-9a-f]{128}$/.test(signature)) return false;
  const key = await crypto.subtle.importKey("raw", fromHex(signer), "Ed25519", false, ["verify"]);
  return crypto.subtle.verify("Ed25519", key, fromHex(signature), utf8(what + body));
};

const text = (value: unknown): value is string => typeof value === "string";
const signed = (value: any): value is Signed => text(value?.body) && text(value?.signature);

/** Opens with these keys, or undefined. */
export async function unseal(keys: Keys, sealed: Uint8Array): Promise<string | undefined> {
  const { Decrypter } = await import("age-encryption");
  const opening = new Decrypter();
  opening.addIdentity(keys.identity);
  return opening.decrypt(sealed, "text").catch(() => undefined);
}

const NOT = "This is not a backup of ADE";
const BROKEN = "This backup was changed or cut, so it can't be used";
const NEWER = "A newer ADE made this backup. Update ADE here first";

/** What is in a backup, as its computer wrote it. Throws an error whose message can be shown. */
export async function openFile(keys: Keys, file: Uint8Array): Promise<unknown> {
  const end = file.subarray(0, 64).indexOf(10);
  const line = new TextDecoder().decode(file.subarray(0, Math.max(0, end)));
  const [, version, print] = /^ade-backup-(\d{1,9}) ([0-9a-f]{16})$/.exec(line) ?? [];
  if (version === undefined) throw new Error(NOT);
  if (`ade-backup-${version}` !== LINE) throw new Error(NEWER);
  if (print !== (await printOf(keys.recipient))) throw new Error("This backup was made for other words");
  const opened = await unseal(keys, file.subarray(end + 1));
  if (opened === undefined) throw new Error(BROKEN);
  const { permit, backup } = json(opened) ?? {};
  // Everybody can seal for the words. Only who has them can say which computer may.
  if (!signed(permit) || !signed(backup) || !(await isRight(keys.signer, PERMIT, permit))) throw new Error("Somebody without your words made this backup, so it can't be used");
  const computer = json(permit.body)?.computer;
  if (!text(computer) || !(await isRight(computer, `${LINE}\n`, backup))) throw new Error("The computer that these words know did not make this backup, so it can't be used");
  const body = json(backup.body);
  if (body?.computer !== computer) throw new Error(BROKEN);
  return body;
}

export function json(text: string): any {
  try {
    return JSON.parse(text);
  } catch {
    return undefined;
  }
}
