// A made-up project for the checks of the chat: its sessions, its pictures and its turns.
import type { Page } from "playwright-core";
import type { Image, Turn } from "../../../packages/client/src/protocol.ts";
import { CHANGES } from "../../../packages/client/test/made.ts";
import type { FakeServer } from "../../../packages/client/test/fake-server.ts";

type Picture = { name: string; width: number; height: number; draw: "before" | "after" | "wide" };

/** Draws made-up screenshots in the page, because nothing else here can write a PNG. */
export async function pictures<Name extends string>(page: Page, server: FakeServer, wanted: Record<Name, Picture>): Promise<Record<Name, Image>> {
  const drawn: [string, string][] = await page.evaluate((all) => Object.entries(all as Record<string, Picture>).map(([key, { width, height, draw }]) => {
    const canvas = document.createElement("canvas");
    Object.assign(canvas, { width, height });
    const c = canvas.getContext("2d")!;
    const unit = draw === "wide" ? height / 500 : width / 375;
    const box = (colour: string, x: number, y: number, w: number, h: number, r = 0) => { c.fillStyle = colour; c.beginPath(); c.roundRect(x * unit, y * unit, w * unit, h * unit, r * unit); c.fill(); };
    const text = (words: string, x: number, y: number, size: number, colour = "#1a1a1a", weight = 500) => { c.fillStyle = colour; c.font = `${weight} ${size * unit}px system-ui`; c.fillText(words, x * unit, y * unit); };
    if (draw === "wide") {
      box("#f4f5f7", 0, 0, width / unit, 500);
      box("#1f3a2c", 0, 0, width / unit, 44);
      text("Storefront admin", 20, 28, 15, "#fff", 600);
      for (let i = 0; i < 6; i++) { box("#fff", 24, 70 + i * 66, width / unit - 48, 54, 8); text(`Order ${1042 + i}`, 44, 102 + i * 66, 15); text("Paid", width / unit - 90, 102 + i * 66, 14, "#2f6b4a"); }
    } else {
      box("#fff", 0, 0, 375, height / unit);
      text("Storefront", 20, 42, 17, "#1a1a1a", 650); text("Basket (1)", 285, 42, 13, "#666");
      text("Checkout", 20, 108, 24, "#1a1a1a", 700);
      box("#d8e4dc", 20, 134, 72, 72, 8); c.fillStyle = "#2f6b4a"; c.beginPath(); c.arc(56 * unit, 170 * unit, 18 * unit, 0, 7); c.fill();
      text("Stoneware mug", 108, 164, 15, "#1a1a1a", 600); text("€18.00", 305, 164, 15, "#1a1a1a", 600); text("Forest green, 1 item", 108, 188, 13, "#666");
      c.strokeStyle = "#bbb"; c.strokeRect(20 * unit, 262 * unit, 335 * unit, 46 * unit); text("Delivery address", 20, 250, 13); text("12 Harbour Street", 34, 291, 15);
      text("Delivery", 20, 346, 14, "#666"); text("€4.50", 312, 346, 14); text("Total", 20, 378, 16, "#1a1a1a", 700); text("€22.50", 302, 378, 16, "#1a1a1a", 700);
      const top = height / unit - (draw === "before" ? 280 : 120);
      box("#2f6b4a", 20, 402, 335, 50, 6); text("Pay €22.50", 145, 433, 15, "#fff", 600);
      box("#17211c", 0, top, 375, 300);
      text("We use cookies", 20, top + 36, 16, "#fff", 600);
      if (draw === "before") { box("#fff", 20, top + 150, 335, 46, 6); text("Accept all", 150, top + 179, 14, "#111", 600); c.strokeStyle = "#789"; c.strokeRect(20 * unit, (top + 208) * unit, 335 * unit, 46 * unit); text("Only what is needed", 120, top + 237, 14, "#fff"); }
      else { box("#fff", 20, top + 54, 162, 44, 6); text("Accept all", 65, top + 81, 14, "#111", 600); text("Only needed", 228, top + 81, 14, "#fff"); }
    }
    return [key, canvas.toDataURL("image/png").split(",")[1]!] as [string, string];
  }), wanted as Record<string, Picture>);
  return Object.fromEntries(drawn.map(([key, data]) => [key, server.keep(wanted[key as Name].name, Buffer.from(data, "base64"))!])) as Record<Name, Image>;
}

export const MINUTE = 60_000;

/** Adds a turn with rows like a real one. Returns what the server would say about it. */
export function addTurn(server: FakeServer, id: string, name: string, { ask, work, answer, minutes = 21, images = [], question = false, changed = false, tell = true }: {
  ask: string; work: number; answer: string; minutes?: number; images?: Image[][]; question?: boolean; changed?: boolean; tell?: boolean;
}): Turn {
  const start = server.rows(id).length;
  const now = Date.now();
  const keep = [start];
  let steps = 0;
  server.add(id, { kind: "user", rowId: `${name}-u`, text: ask });
  for (let i = 0; i < work; i++) {
    const rowId = `${name}-${i}`;
    if (i % 9 === 4) server.add(id, { kind: "text_start", rowId }, { kind: "text_delta", rowId, text: `Part ${i}: the banner has a fixed height, so I look at what else uses it. This goes on for a second line on most screens.` }, { kind: "text_end", rowId });
    else {
      steps++;
      const [verb, target, result] = ([["Read", "src/checkout/banner.tsx", "84 lines"], ["Run", "pnpm test checkout", "48 passed"], ["Edit", "src/checkout/banner.css", "+4 −9"]] as const)[i % 3]!;
      server.add(id, { kind: "tool_start", rowId, verb, target }, { kind: "tool_end", rowId, ok: true, result, preview: "ok", outputBytes: 2, ...(images[1] && i === 6 ? { images: images[1] } : {}) });
    }
  }
  if (question) {
    const rowId = `${name}-q`;
    keep.push(server.rows(id).length);
    server.add(id, { kind: "question", rowId, message: "", fields: [{ key: "banner", title: "Banner", description: "What should happen to the banner?", required: true, type: "choice", default: null, custom: null, options: [{ value: "short", title: "keep the banner, but make it shorter", description: "" }] }] },
      { kind: "question_end", rowId, result: "answered", content: { banner: "short" } });
  }
  keep.push(server.rows(id).length);
  server.add(id, { kind: "text_start", rowId: `${name}-a` }, { kind: "text_delta", rowId: `${name}-a`, text: answer }, { kind: "text_end", rowId: `${name}-a` });
  if (images[0]) {
    keep.push(server.rows(id).length);
    for (const image of images[0]) server.add(id, { kind: "image", rowId: `${name}-i`, index: keep.at(-1)!, image });
  }
  const turn: Turn = { start, end: server.rows(id).length - 1, startedAt: now - minutes * MINUTE, endedAt: now, steps, images: images.flat().length, keep, changed };
  if (tell) server.turn(id, turn);
  return turn;
}

export function story(server: FakeServer): void {
  const ago = (minutes: number) => Date.now() - minutes * MINUTE;
  const sessions = {
    pay: { title: "Cookie banner hides Pay button", project: "storefront", branch: "fix-94", status: "done", statusAt: ago(3), changes: { rev: 1, files: 4, added: 31, removed: 58 } },
    limits: { title: "Add rate limits per API key", project: "acme-api", branch: "rate-limits", status: "running", statusAt: ago(11), steers: true, changes: { rev: 1, files: 3, added: 36, removed: 4 } },
    invoices: { title: "Move invoices to the new API", project: "acme-api", branch: "invoices", status: "done", statusAt: ago(40), changes: { rev: 1, files: 9, added: 204, removed: 88 } },
  } as const;
  for (const [id, about] of Object.entries(sessions)) {
    server.about.set(id, { ...about, model: "Opus 5.6", folder: "/work/storefront" });
    server.changes.set(id, CHANGES);
  }
}

export const THOUGHT = "The user wants the lookups to be faster.\n\n- An index on `token` is enough, because each request asks for one session.\n- The table is small, so the migration can run while the shop is open.";
/** The agent thinks. `says` is all that it has thought so far, and `ends` closes the line. */
export function think(server: FakeServer, session: string, rowId: string) {
  server.texts.set(rowId, "");
  server.add(session, { kind: "tool_start", rowId, verb: "Think", target: "", thought: true });
  return {
    says: (text: string) => void server.texts.set(rowId, text),
    ends: (ms = 12_000) => server.add(session, { kind: "tool_end", rowId, ok: true, result: "", ms, preview: "", outputBytes: new TextEncoder().encode(server.texts.get(rowId)).length }),
  };
}

export const SUMMARY = "The task is to stop the login redirect loop of ACME-482.\n\n**Done:** `src/middleware/auth.ts` skips public routes and clears the old cookie. The tests pass.\n\n**Next:** add an index for session lookups, in `db/migrations`.";
/** The agent makes its context smaller. Gives what ends it. */
export function compact(server: FakeServer, session: string, rowId: string) {
  server.add(session, { kind: "tool_start", rowId, verb: "Compact", target: "context", compaction: { before: 367_000 } });
  return (end: { after?: number; summary?: string; fails?: string; stopped?: true } = {}) => {
    const { after, summary = "", fails, stopped } = end;
    server.texts.set(rowId, summary);
    const compaction = { ...(after === undefined ? {} : { before: 367_000, after }), ...(stopped ? { stopped } : {}) };
    server.add(session, { kind: "tool_end", rowId, ok: fails === undefined && !stopped, result: fails ?? (stopped ? "stopped" : ""), ms: 12_000, preview: summary.slice(0, 200), outputBytes: new TextEncoder().encode(summary).length, compaction });
  };
}

/** A page as an agent shows it: bars with their numbers, and a legend. */
export const CHART = {
  title: "Slow requests before and after the index",
  height: 300,
  html: (() => {
    const all = [["GET /orders", 412, 38], ["GET /invoices", 286, 61], ["POST /checkout", 194, 183], ["GET /customers", 121, 24]] as const;
    const bar = (y: number, ms: number, colour: number) => `<rect x="130" y="${y}" width="${ms}" height="12" rx="3" fill="var(--series-${colour})"/><text x="${138 + ms}" y="${y + 10}">${ms} ms</text>`;
    return `<style>h2{margin:0 0 2px;font-size:16px}p{margin:0 0 10px;color:var(--dim)}svg{width:100%;font-size:12px}text{fill:var(--dim)}.name{fill:var(--text)}</style>
<h2>95% of requests are faster than this</h2><p>In the test shop, 2,000 requests for each</p>
<svg viewBox="0 0 620 196"><rect x="130" y="0" width="10" height="10" rx="2" fill="var(--series-2)"/><text x="146" y="10">Before</text><rect x="200" y="0" width="10" height="10" rx="2" fill="var(--series-1)"/><text x="216" y="10">After</text>
${all.map(([name, before, after], i) => `<g><title>${name}: ${before} ms before, ${after} ms after</title><text class="name" x="0" y="${46 + i * 42}">${name}</text>${bar(28 + i * 42, before, 2)}${bar(42 + i * 42, after, 1)}</g>`).join("\n")}</svg>`;
  })(),
};
export function showPage(server: FakeServer, id: string, rowId: string, { title, height, html }: typeof CHART): void {
  server.texts.set(rowId, html);
  server.add(id, { kind: "page", rowId, title, height });
}
