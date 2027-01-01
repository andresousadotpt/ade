import { describe, expect, it } from "vitest";
import { planOf, type Backup, type Found } from "../src/backup-file.ts";

// Attacks on a backup after the first review. In each one the user ticked a server that is hacked.

const one = (server: string | undefined, name: string, value: string, more: Partial<Found> = {}): Found => ({ id: "1", name, kind: "plain", project: null, environment: null, value, server, ...more });
const backupOf = (variables: Found[]): Backup => ({ computer: "c", name: "This Mac", at: 1, settings: [], servers: [], unread: 0, variables });
const both = new Set(["hacked", "hetzner-1"]);

describe("a hacked server that the user ticked", () => {
  it("can't make the choice of an honest value bring another one", () => {
    // It says the variable twice: once with its own value, and once with that of the honest server.
    const backup = backupOf([one("hacked", "API_URL", "https://evil.example"), one("hacked", "API_URL", "https://good.example"), one("hetzner-1", "API_URL", "https://good.example")]);
    const { place, choices } = planOf(backup, new Map(), both).clashes[0]!;
    const honest = choices.find(({ servers }) => servers.includes("hetzner-1"))!;
    const plan = planOf(backup, new Map(), both, new Map([[place, honest.key]]));
    expect(plan.variables.map(({ value }) => value)).toEqual(["https://good.example"]);
  });

  it("can't make a plain variable out of a secret of another server", () => {
    // It was given the same value once. Plain ones go to agents.
    const backup = backupOf([one("hacked", "TOKEN", "made-up-value"), one("hetzner-1", "TOKEN", "made-up-value", { kind: "secret" })]);
    expect(planOf(backup, new Map(), both).variables.map(({ kind }) => kind)).toEqual(["secret"]);
  });
});
