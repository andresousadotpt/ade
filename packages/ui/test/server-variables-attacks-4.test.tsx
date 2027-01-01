import type { Server, Shared, Variable, Variables } from "@ade/client";
import { renderToStaticMarkup } from "react-dom/server";
import { expect, it, vi } from "vitest";

vi.mock("../src/core.ts", () => ({ client: { home: {} } }));
vi.mock("../src/app.ts", () => ({ isMac: false }));
vi.hoisted(() => {
  const none = new Proxy(() => {}, { get: (_, name) => (name === Symbol.toPrimitive ? () => "" : none), apply: () => none }) as never;
  Object.assign(globalThis, { indexedDB: { open: () => ({}) }, window: { ade: { bench: false, setup: () => ({ role: "server", step: "done", fixed: true }) }, addEventListener() {}, matchMedia: () => none }, document: none, localStorage: { getItem: () => null, setItem() {} } });
});
const { choicesOf, spread } = await import("../src/all-variables.ts");
const { VariableDialogs } = await import("../src/variable-dialogs.tsx");
const server = (key: string, name: string): Server => ({ key, id: key || "home", name, state: "ready", lastSeen: null, machine: undefined });
const [home, hetzner, evil] = [server("", "This Mac"), server("h", "hetzner-1"), server("e", "homelab")];
const made = (more: Partial<Variable> = {}): Variable => ({ id: "1", name: "TOKEN", kind: "secret", project: null, environment: null, value: null, createdAt: 1, updatedAt: 1, usedAt: null, unseen: false, ...more });
const said = (variables: Variable[], projects: Variables["projects"] = []): Variables => ({ variables, projects, broken: [], uses: [], programs: "" });
const draw = (servers: Server[], answers: Map<string, Variables>, variables: unknown[], open: "change" | "servers") => {
  const shared = { machines: ["home", "h", "e"].map((id) => ({ id, recipient: "age1pq" })), variables } as unknown as Shared;
  const all = spread(servers, answers, shared);
  return renderToStaticMarkup(<VariableDialogs open={{ do: open, variable: all[0]! }} book={{ servers, answers, shared, all, choices: choicesOf(servers, answers) }} first={null} close={() => {}} finish={() => {}} />);
};
const row = (html: string, name: string) => (html.split("<li").find((one) => one.includes(`data-name="${name}"`)) ?? "").split("</li>")[0]!;

it("gives no tick to a server that says an id that this computer knows nothing about", () => {
  // The giver of hetzner-1 was removed, so the daemon reports no box. homelab signs nothing, and only answers.
  const html = draw([home, hetzner, evil], new Map([["", said([])], ["h", said([made()])], ["e", said([made()])]]), [], "change");
  expect.soft(row(html, "homelab")).not.toContain("checked");
  expect.soft(row(html, "homelab")).toContain("Only this server itself says");
});

it("doesn't offer all projects when the project can't be told", () => {
  // Two folders with one name that are shown the same way.
  const [a, b] = ["/home/a/acme-api", "/home/b/acme-api"].map((key) => ({ key, name: "acme-api" }));
  const html = draw([home, hetzner], new Map([["", said([made({ project: a! })], [a!, b!])], ["h", said([])]]), [{ id: "1", machine: "home", at: 1, since: null, claimed: false }], "servers");
  expect(row(html, "hetzner-1")).toContain("disabled");
});
