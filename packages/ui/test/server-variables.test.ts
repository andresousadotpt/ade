import { Decrypter, generateHybridIdentity, identityToRecipient } from "age-encryption";
import type { Server, Shared, Variable, Variables } from "@ade/client";
import { describe, expect, it } from "vitest";
import { choiceOf, choicesOf, clientsWith, lostServers, missingOn, onlyAway, onWords, spread, thereAlready, whyNot } from "../src/all-variables.ts";
import { newId, seal } from "../src/seal.ts";

const server = (key: string, name: string, state: Server["state"] = "ready"): Server => ({ key, id: key || "home", name, state, lastSeen: null, machine: undefined });
const [here, hetzner, mini] = [server("", "This Mac"), server("h", "hetzner-1"), server("m", "mac-mini")];
const all = [here, hetzner, mini];
const made = (id: string, name: string, more: Partial<Variable> = {}): Variable => ({ id, name, kind: "secret", project: null, environment: null, value: null, createdAt: 1, updatedAt: 1, usedAt: null, unseen: false, ...more });
const said = (variables: Variable[], projects: [string, string][] = [], broken: string[] = []): Variables => ({ variables, projects: projects.map(([key, name]) => ({ key, name })), broken, uses: [], programs: "" });
const group = (more: Partial<Shared>): Shared => ({ me: "home", machines: [], items: [], waiting: [], door: null, removedBy: null, ...more }) as Shared;

describe("one list for all servers", () => {
  const acme = (folder: string) => ({ key: folder, name: "acme-api" });
  const answers = new Map([
    ["h", said([made("1", "DATABASE_URL", { project: acme("/srv/acme-api"), usedAt: 5 }), made("2", "LOG_LEVEL", { kind: "plain", value: "debug" })], [["/srv/acme-api", "acme-api"]])],
    ["m", said([made("2", "LOG_LEVEL", { kind: "plain", value: "warning" }), made("1", "DATABASE_URL", { project: acme("/work/acme-api"), usedAt: 9 })], [["/work/acme-api", "acme-api"]], ["1"])],
  ]);
  const shared = group({ variables: [{ id: "1", machine: "h", at: 1 }, { id: "1", machine: "home", at: 1 }, { id: "9", machine: "m", at: 1 }] });
  const list = spread(all, answers, shared);

  it("has a variable once, with the servers that have it", () => {
    expect(list.map(({ name, on }) => [name, on.map((one) => one.server.name)])).toEqual([["DATABASE_URL", ["hetzner-1", "mac-mini"]], ["LOG_LEVEL", ["hetzner-1", "mac-mini"]]]);
    expect(list[0]).toMatchObject({ usedAt: 9, project: "acme-api", differs: false });
    expect(list[0]!.on.map(({ broken }) => broken)).toEqual([false, true]);
  });

  it("doesn't choose between different values", () => expect(list[1]).toMatchObject({ differs: true, value: null }));

  it("says where a variable is, and where it should be and isn't", () => {
    expect(onWords(list[0]!, all)).toBe("on every server");
    expect(onWords(list[1]!, all)).toBe("on hetzner-1 and mac-mini");
    expect(missingOn(list[0]!, 2)).toEqual([]);
    expect(missingOn(list[0]!, 60_000)).toEqual([here]);
  });

  it("knows one project by its name, with its folder on each server", () => {
    const [choice, ...more] = choicesOf(all, answers);
    expect(more).toEqual([]);
    expect([...choice!.at]).toEqual([["h", "/srv/acme-api"], ["m", "/work/acme-api"]]);
    expect(choiceOf([choice!], list[0]!)).toBe(choice);
    expect(choiceOf([choice!], list[1]!)).toBeUndefined();
    expect(whyNot(hetzner, answers.get("h"), "age1", choice!)).toBeUndefined();
    expect(whyNot(here, said([]), "age1", choice!)).toContain("acme-api is not there");
    expect(whyNot(here, said([]), "age1", null)).toBeUndefined();
    expect(whyNot(here, said([]), null, null)).toBe("Update ADE there first");
    expect(whyNot(here, said([], [["/a", "acme-api"], ["/b", "acme-api"]]), "age1", choice!)).toContain("Two projects there");
    expect(whyNot(server("x", "homelab", "offline"), undefined, "age1", choice!)).toContain("homelab is offline");
    expect([...thereAlready(list, "DATABASE_URL", choice!, null, ["", "h"]).keys()]).toEqual(["h"]);
    expect(thereAlready(list, "DATABASE_URL", null, null, ["", "h"]).size).toBe(0);
  });

  it("counts what only a server that is away has", () => {
    const away = { ...mini, state: "offline" as const };
    expect(onlyAway([here, hetzner, away], list, shared)).toEqual([{ server: away, count: 1 }]);
  });
});

describe("a computer of the group that runs no agents", () => {
  const homelab = { ...server("x", "homelab"), machine: { id: "x", name: "homelab", client: true, lastSeen: 7 } as Server["machine"] };
  const answers = new Map([["", said([made("1", "TOKEN")])], ["h", said([made("1", "TOKEN")])], ["m", said([made("1", "TOKEN")])]]);
  const box = (id: string, machine: string) => ({ id, machine, at: 1, since: 1, claimed: false });
  const shared = group({ machines: [homelab.machine!], variables: [box("1", "home"), box("1", "h"), box("1", "m"), box("1", "x"), box("2", "x")] });
  const list = spread(all, answers, shared);

  it("is named with what it has from before", () => {
    expect(onWords(list[0]!, all)).toBe("on every server and homelab");
    expect(clientsWith(list[0]!).map(({ name, lastSeen }) => [name, lastSeen])).toEqual([["homelab", 7]]);
    expect(onlyAway(all, list, shared).map(({ server, count }) => [server.name, count])).toEqual([["homelab", 1]]);
  });

  it("is also there when this computer is the only server", () => {
    const [one] = spread([here], answers, shared);
    expect(onWords(one!, [here])).toBe("on This Mac and homelab");
  });

  it("is not blamed for what it didn't take, and gets nothing new", () => {
    expect(missingOn(list[0]!, 1e9)).toEqual([]);
    expect(whyNot(homelab, undefined, "age1", null)).toBe("It only controls other computers");
  });

  it("is not worth a line when it has nothing of its own", () => {
    expect(onlyAway(all, list, { ...shared, variables: shared.variables!.filter(({ id }) => id === "1") })).toEqual([]);
  });
});

describe("after a server is lost", () => {
  const removed = [{ id: "old", name: "homelab", at: 100 }];
  const boxes = ["1", "2", "3", "4", "5"].map((id) => ({ id, machine: "old", at: 50 }));
  const names = new Map([["4", { name: "STAGING_KEY", kind: "secret" as const }], ["3", { name: "LOG_LEVEL", kind: "plain" as const }]]);

  it("lists its secrets, and which of them have a new value everywhere", () => {
    const answers = new Map([
      ["", said([made("1", "DATABASE_URL", { updatedAt: 150, valueAt: 150 }), made("2", "NPM_TOKEN", { updatedAt: 150, valueAt: 150 }), made("3", "LOG_LEVEL", { kind: "plain", value: "debug" })])],
      ["h", said([made("1", "DATABASE_URL", { updatedAt: 160 }), made("2", "NPM_TOKEN", { updatedAt: 40 })])],
    ]);
    // This computer gave hetzner-1 both of them, and then a new value of one.
    const given = [{ id: "1", machine: hetzner.id!, at: 160 }, { id: "2", machine: hetzner.id!, at: 40 }];
    const shared = group({ removed, variables: [...boxes, ...given] });
    const [lost] = lostServers(spread([here, hetzner], answers, shared), shared, names);
    // The second one only got the old value later.
    expect(lost!.secrets.map(({ variable, replaced }) => [variable.name, replaced])).toEqual([["DATABASE_URL", true], ["NPM_TOKEN", false]]);
    // This computer took the old value again, for example in a new group.
    const back = new Map([["", said([made("1", "DATABASE_URL", { updatedAt: 150, valueAt: 50 })])]]);
    expect(lostServers(spread([here], back, shared), shared, names)[0]!.secrets.map(({ replaced }) => replaced)).toEqual([false]);
    // Without a word of this computer, a new time is only what hetzner-1 says.
    const alone = group({ removed, variables: boxes });
    expect(lostServers(spread([here, hetzner], answers, alone), alone, names)[0]!.secrets.some(({ replaced }) => replaced)).toBe(false);
    expect(lost).toMatchObject({ gone: ["STAGING_KEY"], unnamed: 1, ids: ["1", "2", "3", "4", "5"] });
  });

  it("is quiet when there was no secret", () => {
    const shared = group({ removed, variables: [boxes[2]!] });
    expect(lostServers([], shared, names)).toEqual([]);
    expect(lostServers([], undefined, names)).toEqual([]);
  });
});

describe("sealing", () => {
  it("makes what the server opens, and nothing that shows the name or the value", async () => {
    const identity = await generateHybridIdentity();
    const label = { id: newId(), name: "DATABASE_URL", kind: "secret" as const, project: "/srv/acme-api", environment: null };
    const value = "made up, with ü and\nlines".repeat(1_000);
    const sealed = Uint8Array.from(atob(await seal(await identityToRecipient(identity), label, value)), (one) => one.charCodeAt(0));
    expect(new TextDecoder("latin1").decode(sealed)).not.toMatch(/DATABASE_URL|made up/);
    const opening = new Decrypter();
    opening.addIdentity(identity);
    const text = await opening.decrypt(sealed, "text");
    const line = text.indexOf("\n");
    expect(JSON.parse(text.slice(0, line))).toEqual(label);
    expect(text.slice(line + 1)).toBe(value);
    expect(label.id).toMatch(/^[0-9a-f]{16}$/);
  });
});
