import type { Agent, Used } from "@ade/client";
import { serverOf } from "@ade/client";
import { useEffect, useRef, useState, useSyncExternalStore, type FormEvent } from "react";
import { AgentIcon } from "./agent-icon.tsx";
import { offeredOf, pickOption, withChosen } from "./agent-choices.ts";
import { useOffered } from "./agent-options.ts";
import { client, useAgentsVersion, useServers } from "./core.ts";
import { Dialog } from "./dialog.tsx";
import { Icon } from "./icons.tsx";
import { ModelPicker } from "./model-picker.tsx";
import { shown, type Row, type Section } from "./page.tsx";
import { COLOURS } from "./project-colours.ts";
import { serverName } from "./server-words.ts";
import { badge } from "./session-list.ts";
import { costOf, hoursOf, MOST, MOST_COLOURS, NO_LIMITS, readAfterLimit, readAfterRestart, readBegin, readEdits, readLimits, readSharedColours, type Limits } from "./shared-values.ts";
import { useSave, useSetting, useSharedItems } from "./synced.ts";
import { mainCurrency, moneyWords, timeWords } from "./usage-words.ts";
import { list } from "./variables.ts";

// The settings that all servers share, from the mockup 40. docs/settings.md is the contract.

const Problem = ({ children }: { children: string }) => (children === "" ? null : <span className="status needs_you"><span role="alert">{children}</span></span>);

// Agents and approvals

type Found = { agent: Agent; /** Who has it, the ones that can be asked first. */ servers: { key: string; name: string; ready: boolean }[] };
function useEveryAgent(): Found[] {
  const servers = useServers();
  useAgentsVersion();
  const found = new Map<string, Found>();
  for (const server of [...servers].sort((a, b) => Number(b.state === "ready") - Number(a.state === "ready"))) {
    for (const agent of client.server(server.key)?.agents() ?? []) {
      const known = found.get(agent.id) ?? { agent, servers: [] };
      known.servers.push({ key: server.key, name: serverName(server), ready: server.state === "ready" });
      found.set(agent.id, known);
    }
  }
  return [...found.values()];
}

/** How sessions begin, and what agents may do. */
export function useAgentRules(): Section[] {
  const agents = useEveryAgent();
  const items = useSharedItems();
  const edits = readEdits(useSetting("edits"));
  const never = edits === "never";
  const goesOn = readAfterRestart(useSetting("after-restart")) === "go-on";
  const afterLimit = readAfterLimit(useSetting("after-limit")) === "go-on";
  return [
    {
      title: "How a new session begins",
      rows: agents.map(({ agent, servers }): Row => {
        const isOwn = Object.keys(readBegin(items?.find(({ item }) => item === `setting/agents/${agent.id}`)?.content)).length > 0;
        return {
          id: `begin-${agent.id}`, name: agent.name, words: "default model effort thinking", icon: <AgentIcon name={agent.name} icon={agent.icon} />,
          about: `${isOwn ? "Your choice" : "What the agent itself takes"}, on ${servers.length > 2 ? `${servers.length} servers` : list(servers.map(({ name }) => name))}`,
          control: <Begin key={agent.id} agent={agent} server={servers[0]!} />,
        };
      }),
      note: agents.length === 0 ? <p className="settings-note">No server has an agent yet.</p> : <p className="settings-note">You can choose something else in the form. Setups and helpers bring their own.</p>,
    },
    {
      title: "Approvals",
      rows: [{
        id: "edits", name: "Editing files without asking", words: "permission setup approval ask", icon: <Icon name="shield" />,
        about: never ? "Each agent asks before each edit, on all servers, whatever a setup or a link says" : "Only an agent in its own copy, when its setup says so",
        state: never ? { words: "Never", tone: "info" } : { words: "As the setup says", tone: "info" },
        control: <Edits never={never} />,
      }],
      note: <p className="settings-note">Commands always ask, except those that you allowed yourself or that the agent's own settings let through.</p>,
    },
    {
      title: "When work is cut off",
      rows: [{
        id: "after-restart", name: "Go on after a restart", words: "resume continue quit close crash update", icon: <Icon name="sync" />,
        about: goesOn ? "Agents that were working when ADE stopped go on by themselves" : "Agents that were working when ADE stopped wait for a message",
        state: goesOn ? { words: "On", tone: "info" } : { words: "Off", tone: "info" },
        control: <AfterRestart goesOn={goesOn} />,
      }, {
        id: "after-limit", name: "Go on after a limit", words: "resume continue plan quota usage reset wait", icon: <Icon name="clock" />,
        about: afterLimit ? "Agents that reach the limit of a plan go on by themselves when it ends" : "Agents that reach the limit of a plan wait for you",
        state: afterLimit ? { words: "On", tone: "info" } : { words: "Off", tone: "info" },
        control: <AfterLimit goesOn={afterLimit} />,
      }],
      note: <p className="settings-note">The agent hears that it was cut off. What needs your yes is asked again. A turn that you stopped stays stopped. After a limit, ADE only goes on when the agent said when it ends.</p>,
    },
  ];
}

function Begin({ agent, server }: { agent: Agent; server: Found["servers"][number] }) {
  const offered = useOffered(server.key, agent.id, server.ready);
  const saved = readBegin(useSetting(`agents/${agent.id}`));
  const { busy, problem, save } = useSave();
  const chosen = offeredOf(offered, saved);
  const options = withChosen(offered, chosen);
  const name = `agents/${agent.id}`;
  return (
    <>
      <Problem>{problem}</Problem>
      {Object.keys(saved).length > 0 && <button type="button" className="secondary" data-testid="begin-reset" data-value={agent.id} aria-label={`Begin ${shown(agent.name)} as the agent itself does`} disabled={busy} onClick={() => save(name, null)}>Reset</button>}
      <ModelPicker
        testId={`begin-${agent.id}`} end agent={agent} name={server.ready ? "No choices yet" : "Not connected"} options={options} server={server.key} disabled={busy}
        pick={(id, value) => save(name, { options: pickOption(options, chosen, id, value) })}
      />
    </>
  );
}

function Edits({ never }: { never: boolean }) {
  const { busy, problem, save } = useSave();
  return (
    <>
      <Problem>{problem}</Problem>
      <button type="button" className="secondary" data-testid="edits-toggle" aria-label={never ? "Let setups say it" : "Always ask before an edit"} disabled={busy} onClick={() => save("edits", never ? null : "never")}>{never ? "Let setups say it" : "Always ask"}</button>
    </>
  );
}

function AfterRestart({ goesOn }: { goesOn: boolean }) {
  const { busy, problem, save } = useSave();
  return (
    <>
      <Problem>{problem}</Problem>
      <button type="button" className="secondary" data-testid="after-restart-toggle" aria-label={goesOn ? "Let agents wait after a restart" : "Let agents go on after a restart"} disabled={busy} onClick={() => save("after-restart", goesOn ? "wait" : null)}>{goesOn ? "Turn off" : "Turn on"}</button>
    </>
  );
}

function AfterLimit({ goesOn }: { goesOn: boolean }) {
  const { busy, problem, save } = useSave();
  return (
    <>
      <Problem>{problem}</Problem>
      <button type="button" className="secondary" data-testid="after-limit-toggle" aria-label={goesOn ? "Let agents wait after a limit" : "Let agents go on after a limit"} disabled={busy} onClick={() => save("after-limit", goesOn ? null : "go-on")}>{goesOn ? "Turn off" : "Turn on"}</button>
    </>
  );
}

// Projects

export function useProjects(): Section[] {
  const sessions = useSyncExternalStore(client.subscribeSessions, client.sessions);
  const servers = useServers();
  const content = useSetting("project-colours");
  const colours = readSharedColours(content);
  const found = new Map<string, { count: number; on: Set<string> }>([...colours.keys()].map((name) => [name, { count: 0, on: new Set() }]));
  for (const { id, project, asker } of sessions) {
    const one = found.get(project) ?? { count: 0, on: new Set() };
    if (!asker) one.count++;
    one.on.add(serverOf(id));
    found.set(project, one);
  }
  const nameOf = (key: string) => serverName(servers.find((server) => server.key === key));
  return [{
    title: "Projects",
    rows: [...found].sort(([a], [b]) => a.localeCompare(b)).map(([name, { count, on }]): Row => {
      const { letters, colour } = badge(name);
      return {
        id: `project-${name}`, testId: "project", dataName: name, name, words: "project colour color", icon: <span className={`badge colour-${colour}`} aria-hidden>{letters}</span>,
        about: count === 0 ? "No session now" : `${count} ${count === 1 ? "session" : "sessions"} on ${list([...on].map(nameOf))}`,
        control: <Colour name={name} colours={colours} />,
      };
    }),
    note: <p className="settings-note">{found.size === 0 ? "A project is here when it has a session." : "A colour that you choose is the same on all your computers."}</p>,
  }];
}

/** In the order of `.colour-0` to `.colour-9`. */
const NAMES = ["Purple", "Pink", "Blue", "Green", "Yellow", "Teal", "Orange", "Lime", "Indigo", "Violet"];
function Colour({ name, colours }: { name: string; colours: Map<string, number> }) {
  const [open, setOpen] = useState(false);
  const { busy, problem, save } = useSave();
  const own = colours.get(name);
  const pick = (colour: number | null) => {
    const next = new Map(colours);
    if (colour === null) next.delete(name);
    else next.set(name, colour);
    save("project-colours", next.size === 0 ? null : Object.fromEntries(next), () => setOpen(false));
  };
  const isFull = own === undefined && colours.size >= MOST_COLOURS;
  const { letters } = badge(name);
  return (
    <>
      <button type="button" className="secondary" data-testid="colour-change" aria-label={`Change the colour of ${shown(name)}`} onClick={() => setOpen(true)}>Change colour</button>
      {open && (
        <Dialog name="colour" title={`Colour of ${shown(name)}`} about="For all your computers" close={() => { if (!busy) setOpen(false); }}>
          <div className="swatches" role="group" aria-label="Colours">
            {NAMES.slice(0, COLOURS).map((words, colour) => (
              <button key={words} type="button" aria-label={words} title={words} aria-pressed={own === colour} data-testid="colour-choice" data-value={colour} disabled={busy || isFull} onClick={() => pick(colour)}><span className={`badge colour-${colour}`}>{letters}</span></button>
            ))}
          </div>
          {isFull && <p className="form-note">{MOST_COLOURS} projects have a colour already.</p>}
          <p className="dialog-error" role="alert">{problem}</p>
          <div className="dialog-actions">
            {own !== undefined && <button type="button" className="secondary" data-testid="colour-none" disabled={busy} onClick={() => pick(null)}>Let ADE choose</button>}
            <button type="button" className="primary" disabled={busy} onClick={() => setOpen(false)}>Done</button>
          </div>
        </Dialog>
      )}
    </>
  );
}

// Usage limits

type Kind = "hours" | "cost";
const hourWords = (hours: number) => `${hours.toLocaleString("en")} ${hours === 1 ? "hour" : "hours"}`;

/** What counts now on each server that answers. An older one doesn't know. */
function useUsed(): Map<string, Used> {
  const servers = useServers();
  const items = useSharedItems();
  const ready = servers.filter(({ state }) => state === "ready").map(({ key }) => key).join();
  const [used, setUsed] = useState(new Map<string, Used>());
  useEffect(() => {
    let on = true;
    const ask = async (key: string): Promise<[string, Used] | undefined> => {
      try {
        return [key, await client.at(key).used()];
      } catch {
        return undefined;
      }
    };
    // `ready` is "" for home alone, and then home is the one that answers.
    void Promise.all(servers.filter(({ state }) => state === "ready").map(({ key }) => ask(key))).then((all) => on && setUsed(new Map(all.filter((one) => one !== undefined))));
    return () => void (on = false);
  }, [ready, servers.length, items]);
  return used;
}

export function useLimits(): Section[] {
  const servers = useServers();
  const used = useUsed();
  const content = useSetting("limits");
  const limits = readLimits(content);
  const now = limits ?? NO_LIMITS;
  const currency = now.cost?.currency ?? mainCurrency({ costs: [...used.values()].flatMap(({ costs }) => costs) }) ?? "USD";
  const state = (words: string | null): Row["state"] => (limits === undefined ? { words: "Can't be read", tone: "needs_you" } : { words: words ?? "No limit", tone: "info" });
  const rows: Row[] = [
    { id: "limit-hours", name: "Hours of work", about: "All agents of a server together, in the last 24 hours", words: "limit usage time", icon: <Icon name="clock" />, state: state(now.hours === null ? null : hourWords(now.hours)), control: <Limit kind="hours" limits={now} currency={currency} /> },
    { id: "limit-cost", name: "Cost", about: "What the agents of a server say, in the last 30 days", words: "limit usage money spend", icon: <Icon name="chart" />, state: state(now.cost && moneyWords(now.cost.amount, now.cost.currency)), control: <Limit kind="cost" limits={now} currency={currency} /> },
  ];
  return [
    { title: "Limits", rows, note: (
      <>
        {limits === undefined && <p className="form-note warning" data-testid="limits-unreadable">Another computer wrote limits that ADE can't read, so there are none now.</p>}
        <p className="settings-note">At a limit, no schedule and no helper starts on that server. What works goes on, and so can you. It is no limit of your bill, because the cost is what agents calculate.</p>
      </>
    ) },
    { title: "Used now", rows: servers.map((server): Row => {
      const one = used.get(server.key);
      const spent = one?.costs.find((cost) => cost.currency === currency)?.amount;
      return {
        id: `used-${server.key}`, testId: "used", dataName: server.name, name: serverName(server), icon: <Icon name={server.key === "" ? "laptop" : "server"} />, words: "limit usage",
        about: one ? `${timeWords(one.ms)} of work in 24 hours, ${spent === undefined ? `and no agent said a cost in ${currency} in 30 days` : `and ${moneyWords(spent, currency)} in 30 days`}` : server.state === "ready" ? "Not known" : "Not connected",
        ...(one?.reached ? { state: { words: `${shown(one.reached)} is reached`, tone: "needs_you" as const } } : {}),
      };
    }) },
  ];
}

const TEXTS: Record<Kind, { title: string; about: string; label: string; wrong: string }> = {
  hours: { title: "Limit the hours of work", about: "For each server, in 24 hours", label: "Hours", wrong: `Choose 1 to ${MOST.hours.toLocaleString("en")} hours` },
  cost: { title: "Limit the cost", about: "For each server, in 30 days", label: "Cost", wrong: `Choose 1 to ${MOST.cost.toLocaleString("en")}, and a currency such as USD` },
};
function Limit({ kind, limits, currency }: { kind: Kind; limits: Limits; currency: string }) {
  const [open, setOpen] = useState(false);
  return (
    <>
      <button type="button" className="secondary" data-testid={`limit-${kind}-change`} aria-label={TEXTS[kind].title} onClick={() => setOpen(true)}>{limits[kind] === null ? "Set a limit" : "Change"}</button>
      {open && <LimitDialog kind={kind} limits={limits} currency={currency} close={() => setOpen(false)} />}
    </>
  );
}

function LimitDialog({ kind, limits, currency, close }: { kind: Kind; limits: Limits; currency: string; close: () => void }) {
  const { title, about, label, wrong } = TEXTS[kind];
  const { busy, problem, save } = useSave();
  const [error, setError] = useState("");
  const field = useRef<HTMLInputElement>(null);
  const money = useRef<HTMLInputElement>(null);
  useEffect(() => field.current!.select(), []);
  const write = (next: Limits) => save("limits", next.hours === null && next.cost === null ? null : next, close);
  const submit = (event: FormEvent) => {
    event.preventDefault();
    const text = field.current!.value;
    const value = kind === "hours" ? hoursOf(text) : costOf(text, money.current!.value.trim().toUpperCase());
    if (value === undefined) return setError(wrong);
    write({ ...limits, [kind]: value });
  };
  return (
    <Dialog name="limit" title={title} about={about} close={() => { if (!busy) close(); }}>
      <form className="variable-form" onSubmit={submit}>
        <div className="limit-fields">
          <label>{label}<input ref={field} type="text" inputMode="decimal" className="value-field" data-testid="limit-value" autoComplete="off" defaultValue={kind === "hours" ? limits.hours ?? "" : limits.cost?.amount ?? ""} readOnly={busy} onInput={() => setError("")} /></label>
          {kind === "cost" && <label>Currency<input ref={money} type="text" className="value-field" data-testid="limit-currency" autoComplete="off" maxLength={10} defaultValue={currency} readOnly={busy} onInput={() => setError("")} /></label>}
        </div>
        <p className="dialog-error" role="alert" data-testid="limit-problem">{error || problem}</p>
        <div className="dialog-actions">
          {limits[kind] !== null && <button type="button" className="secondary apart" data-testid="limit-none" disabled={busy} onClick={() => write({ ...limits, [kind]: null })}>No limit</button>}
          <button type="button" className="refuse" disabled={busy} onClick={close}>Cancel</button>
          <button type="submit" className="primary" data-testid="limit-save" disabled={busy}>{busy ? "Saving" : "Save"}</button>
        </div>
      </form>
    </Dialog>
  );
}
