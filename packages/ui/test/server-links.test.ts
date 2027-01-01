import type { WaitingAccess } from "@ade/client";
import { describe, expect, it } from "vitest";
import { isMore, isSame, linkArcs, linksOf, linkWords, middle, projectWords, readAccess, rowAt, CARD, type LinkLook } from "../src/server-links.ts";

const api = { id: "a1", name: "acme-api" };
const shop = { id: "b2", name: "storefront" };

describe("links between servers", () => {
  it("reads only what it knows", () => {
    expect(readAccess({ level: "ask", projects: [api] })).toEqual({ level: "ask", projects: [api] });
    for (const content of [null, {}, { level: "allow" }, { level: "full" }, { level: "everything", projects: null }, { level: "full", projects: [] }, { level: "full", projects: [{ id: 1 }] }]) expect(readAccess(content).level).toBe("none");
  });

  it("knows what is more", () => {
    const all = { level: "ask", projects: null } as const;
    const one = { level: "ask", projects: [api] } as const;
    expect([isMore({ ...all }, { level: "ask", projects: [api] }), isMore({ level: "ask", projects: [api] }, all), isMore({ level: "read", projects: [shop] }, { level: "full", projects: [api] })]).toEqual([true, false, true]);
    expect(isMore({ level: "none", projects: null }, { level: "read", projects: [api] })).toBe(false);
    expect([isSame({ level: "ask", projects: [api] }, { level: "ask", projects: [{ ...api, name: "another" }] }), isSame({ level: one.level, projects: [api] }, all)]).toEqual([true, false]);
    expect([projectWords(all), projectWords({ projects: [api, shop] })]).toEqual(["All projects", "acme-api and storefront only"]);
    // A yes needs the names, also when there are many.
    expect(projectWords({ projects: ["a", "b", "c", "payroll"].map((name) => ({ id: name, name })) })).toBe("a, b, c and payroll only");
  });

  it("believes the server that is opened up, and then the group", () => {
    const servers = ["m", "h", "x"].map((id) => ({ id }));
    const full = { level: "full", projects: null } as const;
    const items = [
      { item: "access/m/h", content: full }, { item: "access/x/h", content: { level: "read", projects: [api] } }, { item: "access/h/m", content: full },
      { item: "access/m/gone", content: full }, { item: "access/x/m", content: { level: "none", projects: null } }, { item: "machine/m", content: full },
    ];
    const wants: WaitingAccess = { from: "h", ...full, now: { level: "ask", projects: [api] }, by: "h" };
    const look: LinkLook = { links: { links: [{ from: "h", level: "ask", projects: [api], lastUsed: 5, commands: [] }], projects: [api] }, waiting: [wants] };
    const none: LinkLook = { links: { links: [], projects: [] }, waiting: [] };
    const links = linksOf(servers, items, new Map([["m", look], ["h", none]]));
    expect(links).toEqual([
      { from: "h", to: "m", access: { level: "ask", projects: [api] }, wants, sure: true, lastUsed: 5, commands: [] },
      { from: "h", to: "x", access: { level: "read", projects: [api] }, sure: false, lastUsed: null, commands: [] },
    ]);
    // What only the server itself has heard of.
    expect(linksOf(servers, [], new Map([["m", look]])).map(({ from, to }) => [from, to])).toEqual([["h", "m"]]);
    expect(links.map(linkWords)).toEqual(["Asks you first", "Read only"]);
    expect(linkWords({ access: { level: "none", projects: null }, wants })).toBe("Waits for a yes");
  });

  it("never lets two names cover each other", () => {
    const all = [0, 1, 2, 3, 4].flatMap((from) => [0, 1, 2, 3, 4].filter((to) => to !== from).map((to) => ({ from, to })));
    const { arcs, width } = linkArcs(all);
    for (const [i, { label: a }] of arcs.entries()) {
      expect(a.x + 54).toBeLessThanOrEqual(width);
      for (const { label: b } of arcs.slice(i + 1)) expect(Math.abs(a.x - b.x) >= 108 || Math.abs(a.y - b.y) >= 28).toBe(true);
    }
    // Two in a row need no second lane.
    const { arcs: two } = linkArcs([{ from: 0, to: 1 }, { from: 1, to: 2 }]);
    expect(two[0]!.label.x).toBeCloseTo(two[1]!.label.x);
    expect([rowAt({ x: CARD.x + 5, y: middle(1) }, 3), rowAt({ x: CARD.x + 5, y: middle(0) + 70 }, 3), rowAt({ x: 5, y: middle(1) }, 3), rowAt({ x: CARD.x + 5, y: middle(3) }, 3)]).toEqual([1, undefined, undefined, undefined]);
  });
});
