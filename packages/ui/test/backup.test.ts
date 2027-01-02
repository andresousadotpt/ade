import { Encrypter, generateHybridIdentity, identityToRecipient } from "age-encryption";
import { describe, expect, it } from "vitest";
import { cleanFolder, foldersOf, namesOf, openBackup, planOf, type Backup, type Found } from "../src/backup-file.ts";
import { keysOf, newWords, permitFor, printOf, readWords, type Keys } from "../src/kit.ts";
import { seal } from "../src/seal.ts";

/** The words for 32 zeros. */
const ZEROS = [...Array<string>(23).fill("abandon"), "art"];
/** The key of a computer, like the one that its server keeps. Any 24 words have a right one. */
const computer = await keysOf(await newWords());
const keys = await keysOf(ZEROS);

const MADE = { computer: computer.signer, name: "This Mac", at: 1_700_000_000_000, settings: [{ item: "setting/appearance", content: JSON.stringify({ theme: "dark" }) }], servers: [{ id: "a1", name: "hetzner-1", addresses: ["http://hetzner-1:41830"] }], variables: [] as object[], boxes: [] as object[] };
/** What the server of this computer writes. The app suite opens one that really came from it. */
async function file(made: object = MADE, { by = computer, permit = permitFor(keys, computer.signer), to = keys, line = "ade-backup-1" }: { by?: Keys; permit?: ReturnType<typeof permitFor>; to?: Keys; line?: string } = {}): Promise<Uint8Array> {
  const body = JSON.stringify(made);
  const sealing = new Encrypter();
  sealing.addRecipient(to.recipient);
  const sealed = await sealing.encrypt(JSON.stringify({ permit: await permit, backup: { body, signature: await by.sign(`ade-backup-1\n${body}`) } }));
  return Uint8Array.from([...new TextEncoder().encode(`${line} ${await printOf(to.recipient)}\n`), ...sealed]);
}
const problem = (file: Uint8Array, by = keys) => openBackup(by, file).then(() => "it opened", (error: Error) => error.message);

describe("the 24 words", () => {
  it("are new each time, and come back from what was typed", async () => {
    const words = await newWords();
    expect(words).toHaveLength(24);
    expect(await newWords()).not.toEqual(words);
    expect(await readWords(words.map((word, i) => `${i + 1}. ${word.toUpperCase()}`).join(",\n"))).toEqual({ words });
  });

  it("say what is wrong with them", async () => {
    const say = async (words: string[]) => (await readWords(words.join(" ")) as { problem: string }).problem;
    expect(await say([])).toBe("Type the 24 words");
    expect(await say(ZEROS.slice(1))).toBe("These are 23 words, and a kit has 24");
    expect(await say(ZEROS.with(4, "abandom"))).toMatch(/^Word 5 is not in the list/);
    expect(await say(ZEROS.toReversed())).toMatch(/the order is/);
  });

  it("always give the same keys", async () => {
    expect(await keysOf(ZEROS)).toMatchObject({ recipient: keys.recipient, signer: keys.signer });
    expect([keys.signer, await printOf(keys.recipient)]).toMatchInlineSnapshot(`
      [
        "dff7d9b79889d825f552298c6bb74ee072fad8f7280407edd0fb5ba7b499f4a4",
        "395bfa994db6dcb6",
      ]
    `);
    expect(keys.identity).toMatch(/^AGE-SECRET-KEY-PQ-1[0-9A-Z]+$/);
    expect(computer.recipient).not.toBe(keys.recipient);
  });
});

describe("a backup file", () => {
  it("opens with its words", async () => {
    const box = async (label: object, value: string) => ({ server: "hetzner-1", sealed: await seal(keys.recipient, label as never, value) });
    const label = { id: "1", name: "DATABASE_URL", kind: "secret", project: "/srv/acme-api", environment: null };
    const backup = await openBackup(keys, await file({
      ...MADE, variables: [{ ...label, project: "/work/acme-api", value: "one\ntwo" }, { ...label, name: "PATH", value: "no" }],
      boxes: [await box(label, "three\nfour"), await box({ ...label, kind: "other" }, "x"), { server: "hetzner-1", sealed: "%" }],
    }));
    expect(backup).toEqual({
      computer: computer.signer, name: "This Mac", at: MADE.at, settings: MADE.settings, servers: MADE.servers, unread: 3,
      variables: [{ ...label, project: "/work/acme-api", value: "one\ntwo", server: undefined }, { ...label, value: "three\nfour", server: "hetzner-1" }],
    });
  });

  it("is refused after any change, and when it was cut", async () => {
    const good = await file();
    expect(await problem(good)).toBe("it opened");
    // Opening takes some milliseconds, so the long parts are tested at every 7th byte.
    for (let at = 0; at < good.length; at += at < 64 ? 1 : 7) {
      expect(await problem(good.with(at, good[at]! ^ 1)), `byte ${at}`).not.toBe("it opened");
      expect(await problem(good.subarray(0, at)), `cut at ${at}`).not.toBe("it opened");
    }
    expect(await problem(Uint8Array.from([...good, 0]))).toMatch(/changed or cut/);
    // It only computes, and a busy computer needs longer than the usual 5 seconds.
  }, 60_000);

  it("says why it can't be used", async () => {
    const other = await keysOf(await newWords());
    expect(await problem(new TextEncoder().encode("A letter\n"))).toBe("This is not a backup of ADE");
    expect(await problem(new Uint8Array())).toBe("This is not a backup of ADE");
    expect(await problem(await file(MADE, { line: "ade-backup-2" }))).toMatch(/^A newer ADE made this/);
    expect(await problem(await file(), other)).toBe("This backup was made for other words");
    // Everyone can have the public half of the words.
    expect(await problem(await file(MADE, { permit: permitFor(other, computer.signer) }))).toMatch(/^Somebody without your words/);
    expect(await problem(await file(MADE, { by: other }))).toMatch(/^The computer that these words know did not/);
    expect(await problem(await file({ ...MADE, computer: other.signer }))).toMatch(/changed or cut/);
    expect(await problem(await file({ ...MADE, settings: "none" }))).toMatch(/can't read/);
  });
});

describe("what goes to this computer", () => {
  const one = (id: string, name: string, project: string | null, value: string, server?: string): Found => ({ id, name, kind: "secret", project, environment: null, value, server });
  const SERVERS = [{ id: "a1", name: "hetzner-1", addresses: [] }, { id: "b2", name: "mac-mini", addresses: [] }];
  const backup: Backup = {
    computer: computer.signer, name: "This Mac", at: 1, settings: [], servers: SERVERS, unread: 0,
    variables: [
      one("1", "TOKEN", "/work/acme-api", "a"), one("2", "PORT", null, "b"), one("1", "TOKEN", "/srv/acme-api", "other", "a1"), one("3", "ONLY_THERE", "/srv/acme-api", "c", "a1"), one("4", "TOKEN", "/srv/storefront", "d", "a1"),
      one("4", "TOKEN", "/home/storefront", "e", "b2"), one("5", "BOTH", null, "f", "a1"), one("5", "BOTH", null, "f", "b2"),
    ],
  };
  const both = new Set(["a1", "b2"]);
  const shortOf = (variables: { name: string; project: string | null; value: string }[]) => variables.map(({ name, project, value }) => [name, project, value]);

  it("is only what this computer had, until the user takes the part of another server", () => {
    expect(foldersOf(backup)).toEqual([{ path: "/work/acme-api", servers: [undefined] }]);
    expect(planOf(backup, new Map())).toMatchObject({ clashes: [], beaten: [] });
    expect(shortOf(planOf(backup, new Map()).variables)).toEqual([["TOKEN", "/work/acme-api", "a"], ["PORT", null, "b"]]);
    expect(foldersOf(backup, new Set(["a1"])).map(({ path, servers }) => [path, ...servers])).toEqual([["/work/acme-api", undefined], ["/srv/acme-api", "a1"], ["/srv/storefront", "a1"]]);
  });

  it("has each place once, and asks when other servers have different values for it", () => {
    const here = new Map([["/srv/acme-api", "/new/acme-api"], ["/work/acme-api", "/new/acme-api"], ["/srv/storefront", "/new/storefront"], ["/home/storefront", "/new/storefront"]]);
    const plan = planOf(backup, here, both);
    const sure = [["TOKEN", "/new/acme-api", "a"], ["PORT", null, "b"], ["ONLY_THERE", "/new/acme-api", "c"], ["BOTH", null, "f"]];
    expect(shortOf(plan.variables)).toEqual(sure);
    expect(plan.beaten).toEqual(["TOKEN"]);
    const [clash] = plan.clashes;
    expect(plan.clashes).toHaveLength(1);
    expect(clash).toMatchObject({ name: "TOKEN", project: "/new/storefront", picked: undefined, choices: [{ servers: ["a1"], project: "/srv/storefront" }, { servers: ["b2"], project: "/home/storefront" }] });
    const picked = planOf(backup, here, both, new Map([[clash!.place, clash!.choices[1]!.key]]));
    expect(picked.clashes[0]!.picked).toBe(clash!.choices[1]!.key);
    expect(shortOf(picked.variables)).toEqual([...sure.slice(0, 3), ["TOKEN", "/new/storefront", "e"], sure[3]]);
  });

  it("says which server is which when two have one name", () => {
    expect([undefined, "a1", "b2"].map(namesOf(backup))).toEqual(["This Mac", "hetzner-1", "mac-mini"]);
    const same = namesOf({ ...backup, servers: [...SERVERS, { id: "c3".repeat(32), name: "This Mac", addresses: [] }] });
    expect([same("c3".repeat(32)), same("d4".repeat(32))]).toEqual(["This Mac (c3c3 c3c3 c3c3 c3c3)", "A server (d4d4 d4d4 d4d4 d4d4)"]);
  });

  it("takes a folder without what is after it", () => {
    expect([" /work/acme-api/ ", "/", "/work//"].map(cleanFolder)).toEqual(["/work/acme-api", "/", "/work"]);
  });
});

it("opens with the keys of age", async () => {
  // Only to know that the identity has the form that age wants.
  const own = await generateHybridIdentity();
  expect(own.length).toBe(keys.identity.length);
  expect(await identityToRecipient(keys.identity)).toBe(keys.recipient);
});
