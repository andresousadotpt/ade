import type { Server, Shared, Variable, Variables } from "@ade/client";
import type { ReactElement, ReactNode } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { expect, it, vi } from "vitest";

// Presses Save in the dialog without a browser: the fields are made up, and the tick of mac-mini is set.

const sent: { entry: unknown; places: { server: Server; project: string | null }[] }[] = [];
let submit: (() => void) | undefined;
vi.mock("react", async (original) => {
  const react = await original<typeof import("react")>();
  return {
    ...react,
    useRef: (first: unknown) => (first === null ? { current: { value: "made-up-value", focus() {} } } : react.useRef(first)),
    useState: (first: unknown) => {
      const start = typeof first === "function" ? (first as () => unknown)() : first;
      // The servers with a tick are the only set with something in it.
      return start instanceof Set && start.size > 0 ? [new Set([...(start as Set<string>), "m"]), () => {}] : react.useState(start);
    },
  };
});
vi.mock("../src/dialog.tsx", () => ({ Dialog: ({ children }: { children: ReactNode }) => {
  const form = [children].flat().find((one) => (one as ReactElement | undefined)?.type === "form") as ReactElement<{ onSubmit: () => void }>;
  submit = form.props.onSubmit;
  return null;
} }));
vi.mock("../src/save-variables.ts", async (original) => ({ ...(await original<object>()), send: (_: unknown, entries: typeof sent) => { sent.push(...entries); return Promise.resolve(); } }));
vi.mock("../src/core.ts", () => ({ client: { home: {} } }));
vi.mock("../src/app.ts", () => ({ isMac: false }));
vi.hoisted(() => {
  const none = new Proxy(() => {}, { get: (_, name) => (name === Symbol.toPrimitive ? () => "" : none), apply: () => none }) as never;
  Object.assign(globalThis, { indexedDB: { open: () => ({}) }, window: { ade: { bench: false, setup: () => ({ role: "server", step: "done", fixed: true }) }, addEventListener() {}, matchMedia: () => none }, document: none, localStorage: { getItem: () => null, setItem() {} } });
});
const { choicesOf, spread } = await import("../src/all-variables.ts");
const { VariableDialogs } = await import("../src/variable-dialogs.tsx");

it("doesn't make a secret of one project one for all projects", async () => {
  const server = (key: string, name: string): Server => ({ key, id: key || "home", name, state: "ready", lastSeen: null, machine: undefined });
  const servers = [server("", "This Mac"), server("m", "mac-mini")];
  const acme = { key: "/acme", name: "acme-api" };
  const variable: Variable = { id: "1", name: "TOKEN", kind: "secret", project: acme, environment: null, value: null, createdAt: 1, updatedAt: 1, usedAt: null, unseen: false };
  const said = (variables: Variable[]): Variables => ({ variables, projects: [acme], broken: [], uses: [], programs: "" });
  const answers = new Map([["", said([variable])], ["m", said([])]]);
  // mac-mini is connected, and could not take its box. The page says: "Replace it, or take it away there".
  const shared = { machines: ["home", "m"].map((id) => ({ id, recipient: "age1pq" })), variables: ["home", "m"].map((machine) => ({ id: "1", machine, at: 1, since: null, claimed: false })) } as unknown as Shared;
  const all = spread(servers, answers, shared);
  renderToStaticMarkup(<VariableDialogs open={{ do: "change", variable: all[0]! }} book={{ servers, answers, shared, all, choices: choicesOf(servers, answers) }} first={null} close={() => {}} finish={() => {}} />);
  submit!();
  await Promise.resolve();
  expect(sent[0]!.places.map(({ server, project }) => [server.name, project])).toEqual([["This Mac", "/acme"], ["mac-mini", "/acme"]]);
});
