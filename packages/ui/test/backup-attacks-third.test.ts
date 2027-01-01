/// <reference types="node" />
import { Encrypter } from "age-encryption";
import { describe, expect, it } from "vitest";
import { openBackup, planOf, type Backup, type Found } from "../src/backup-file.ts";
import { keysOf, newWords, permitFor, printOf } from "../src/kit.ts";

// Attacks on a backup after the second review.

const computer = await keysOf(await newWords());
const keys = await keysOf(await newWords());

/** A right backup of this computer, with this JSON as the content of one setting. */
async function fileWith(content: string): Promise<Uint8Array> {
  const own = { id: "1", name: "DATABASE_URL", kind: "secret", project: null, environment: null, value: "made-up-value" };
  const body = JSON.stringify({ computer: computer.signer, name: "This Mac", at: 1, settings: [{ item: "setting/x", content }], servers: [], variables: [own], boxes: [] });
  const sealing = new Encrypter();
  sealing.addRecipient(keys.recipient);
  const sealed = await sealing.encrypt(JSON.stringify({ permit: await permitFor(keys, computer.signer), backup: { body, signature: await computer.sign(`ade-backup-1\n${body}`) } }));
  return Uint8Array.from([...new TextEncoder().encode(`ade-backup-1 ${await printOf(keys.recipient)}\n`), ...sealed]);
}

describe("one hacked member", () => {
  it("can't stop the whole restore with a very deep setting", async () => {
    const backup = await openBackup(keys, await fileWith(`${'{"0":'.repeat(8_000)}1${"}".repeat(8_000)}`));
    const { variables } = planOf(backup, new Map());
    // The same as in restoreBackup of packages/client/src/client.ts.
    expect(() => JSON.stringify({ settings: backup.settings, variables })).not.toThrow();
  });

  it("can't make a plain variable out of a secret with a value that is almost the same", () => {
    const one = (server: string, value: string, kind: Found["kind"]): Found => ({ id: "1", name: "TOKEN", kind, project: null, environment: null, value, server });
    const backup: Backup = { computer: "c", name: "This Mac", at: 1, settings: [], servers: [], unread: 0, variables: [one("hacked", "made-up-value ", "plain"), one("hetzner-1", "made-up-value", "secret")] };
    const both = new Set(["hacked", "hetzner-1"]);
    const { place, choices } = planOf(backup, new Map(), both).clashes[0]!;
    const taken = planOf(backup, new Map(), both, new Map([[place, choices[0]!.key]]));
    expect(taken.variables.map(({ kind }) => kind)).toEqual(["secret"]);
  });
});
