import { mentionsIn, type Named, type Names, type Server } from "@ade/client";
import { describe, expect, it } from "vitest";
import { chipsIn, GAP, NOTHING, toField, toSend, type AllChosen } from "../src/chosen.ts";
import { matchNames, nameItems, type NameItem } from "../src/names.ts";
import { choose, triggerAt, type Item } from "../src/suggest.ts";

// Attacks from the review of names with `@`. Each one says what should be.

/** A field where things are chosen as in composer.tsx. */
function field() {
  let text = "";
  let chosen: AllChosen = NOTHING;
  return {
    type: (more: string) => { text += more; },
    pick: (item: Item) => {
      text += "@";
      const at = { text, start: text.length, end: text.length };
      const put = choose(at, triggerAt(at, chipsIn(text, chosen))!, item, chosen);
      chosen = new Map(chosen).set(put.words!, put.one!);
      text = text.slice(0, put.start) + put.text;
    },
    back: (count = 1) => { text = text.slice(0, -count); },
    sent: () => toSend(text.trim(), chosen),
    chips: () => chipsIn(text, chosen).map(({ path }) => path.slice(GAP.length)),
  };
}
const file = (path: string): Item => ({ kind: "file", path });
const codex: NameItem = { kind: "name", name: "Codex", more: "Agent on This Mac", target: { agent: "codex" }, away: false };

describe("attack: a chip and what is sent for it", () => {
  it("a letter right behind a file should not lose its path, nor send the gap", () => {
    for (const more of ["-old", "を見て", "s"]) {
      const one = field();
      one.type("See ");
      one.pick(file("src/reports/orders.ts"));
      one.back();
      one.type(more);
      const { text } = one.sent();
      expect.soft(text, more).not.toContain(GAP);
      expect.soft(text, more).toContain("src/reports/orders.ts");
    }
  });

  it("a letter right behind a name should not send the gap", () => {
    const one = field();
    one.pick(codex);
    one.back();
    one.type("-like");
    expect(one.sent().text).toBe("@Codex-like");
  });

  it("text with a chip from another session should not have the gap", () => {
    expect(toSend(`See @${GAP}orders.ts`, NOTHING).text).not.toContain(GAP);
  });

  it("an agent and a file with the same name should stay two things in the message", () => {
    const one = field();
    one.pick(codex);
    one.pick(file("Codex"));
    expect(one.chips()).toEqual(["Codex", "Codex (2)"]);
    const sent = one.sent();
    // As the chat shows it, and as the server cuts it.
    const files = mentionsIn(sent.text, sent.files, sent.named.map(({ text }) => text)).filter(({ isName }) => !isName);
    expect.soft(files, "the server puts the link to the file in both places").toHaveLength(1);
    const back = toField(sent, NOTHING);
    expect.soft(toSend(back.text, back.chosen), "the file is gone when the message comes back").toEqual(sent);
  });

  it("a name should not hold a file that was chosen, too", () => {
    const one = field();
    // The name of a model is the text of its agent, or of another server.
    one.pick({ ...codex, name: "README.md Pro", target: { agent: "codex", model: "x", server: "b2" } });
    one.pick(file("README.md"));
    const sent = one.sent();
    // The test `a_name_should_stay_text_also_when_a_file_is_called_the_same` has the same for the server.
    expect(mentionsIn(sent.text, sent.files, sent.named.map(({ text }) => text)).map(({ isName, path }) => [isName, path])).toEqual([[true, "README.md Pro"], [false, "README.md"]]);
  });

  it("what comes back should be what the chat showed", () => {
    // Two with the same words, as another app could send them. transcript.tsx takes the first one.
    const named: Named[] = [{ text: "Codex", agent: "codex" }, { text: "Codex", agent: "codex", server: "b2" }];
    const back = toField({ text: "Ask @Codex", named }, NOTHING);
    expect(toSend(back.text, back.chosen).named[0]).toEqual(named.find(({ text }) => text === "Codex"));
  });
});

describe("attack: where a name comes from", () => {
  const server = (key: string, name: string): Server => ({ key, id: key || "me", name, state: "ready", lastSeen: null, machine: undefined });
  const mac = server("", "This Mac");
  const names = (there: Names["there"]): Names => ({
    agents: [{ id: "codex", name: "Codex", models: [] }],
    servers: [{ machine: "me", name: "", agents: false }, ...[...there.keys()].map((machine) => ({ machine, name: "This Mac", agents: true }))],
    there,
  });

  it("another server should not look like this one", () => {
    // The app does not know it, so its name is what the group has.
    const items = nameItems(names(new Map([["b2", [{ id: "codex", name: "Codex", models: [] }]]])), mac, [mac]);
    const seen = matchNames(items, "codex").map(({ name, more }) => `${name}: ${more}`);
    expect(new Set(seen).size).toBe(seen.length);
  });
});
