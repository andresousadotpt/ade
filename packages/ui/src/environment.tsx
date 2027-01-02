import type { Server } from "@ade/client";
import { useState, useSyncExternalStore } from "react";
import { AgentIcon } from "./agent-icon.tsx";
import { choiceOf, lostServers, missingOn, onlyAway, onWords, type Spread } from "./all-variables.ts";
import { agentName, openSession } from "./app.ts";
import { getNow, subscribeNow } from "./clock.ts";
import { copyText } from "./copy.ts";
import { client } from "./core.ts";
import { Icon } from "./icons.tsx";
import { PageView, SectionView, shown, words, type Row, type Section } from "./page.tsx";
import { takeAway } from "./save-variables.ts";
import { awayWords, isClient, serverName } from "./server-words.ts";
import type { Known } from "./use-variables.ts";
import { VariableDialogs, where, type Open } from "./variable-dialogs.tsx";
import { list, PROMISE, whenWords } from "./variables.ts";

// The page Environment: the variables of all servers, what used them, and what a removed server still knows.

const MOST_USES = 50;

export function EnvironmentPage({ servers, book }: { servers: Server[]; book: Known }) {
  const { answers, shared, all, choices, allowed, problems, unread, load } = book;
  const sessions = useSyncExternalStore(client.subscribeSessions, client.sessions);
  useSyncExternalStore(client.subscribeAgents, client.home.agents); // for the icons
  const now = useSyncExternalStore(subscribeNow, getNow);
  const [filtered, setFiltered] = useState<string>();
  const [open, setOpen] = useState<Open>();
  const [done, setDone] = useState("");
  const [failed, setFailed] = useState("");
  const home = servers[0]!;
  /** This computer may run no agents itself, and then one other server is not alone either. */
  const several = servers.some(({ key }) => key !== "");
  /** Without the list of the computers, a dialog could leave out one that has the variable. */
  const isReady = answers.size > 0 && shared !== undefined;
  const project = choices.some(({ key }) => key === filtered) ? filtered : undefined;

  /** Something that needs no dialog. */
  const ask = (done: Promise<unknown>) => void done.then(() => { setFailed(""); load(); }, (error: unknown) => setFailed(words(error)));
  const start = (next: Open) => {
    setDone("");
    setOpen(next);
  };
  const finish = (said: string) => {
    setDone(said);
    setOpen(undefined);
    load();
  };
  const filter = (key: string | undefined, name: string) => (
    <button key={key ?? ""} type="button" data-testid="variable-filter" aria-pressed={key === project} onClick={() => setFiltered(key)}>{name}</button>
  );
  const on = (key: string) => (several ? ` on ${serverName(servers.find((server) => server.key === key))}` : "");

  const row = (variable: Spread): Row => {
    const { id, key, name, kind, value, usedAt, differs } = variable;
    const secret = kind === "secret";
    const broken = variable.on.filter((one) => one.broken);
    const unseen = variable.on.filter((one) => one.variable.unseen);
    const missing = missingOn(variable, now);
    const onlyReplace = secret || broken.length === variable.on.length;
    const about = [
      unseen.length > 0 ? `Secret for ${where(variable)}. Someone added it in a terminal, and an agent can do that, too` : secret ? `Secret for ${where(variable)}` : `Plain variable for ${where(variable)}. Agents can read it`,
      (several || variable.sealedFor.length > 0) && onWords(variable, servers).replace(/^o/, "O"),
      differs && "Different values",
      missing.length > 0 && `${list(missing.map(serverName))} could not take it. Replace it, or take it away there`,
    ];
    return {
      id: `variable-${key}`, testId: "variable", dataName: name,
      name: secret || value === null ? name : `${name} = ${value}`, icon: <Icon name={secret ? "lock" : "terminal"} />,
      about: about.filter(Boolean).join(". "), words: "environment variable",
      state: broken.length > 0 ? { words: several ? `Can't be opened on ${list(broken.map(({ server }) => serverName(server)))}` : "Can't be opened", tone: "needs_you" } : missing.length > 0 ? { words: `Not on ${list(missing.map(serverName))}`, tone: "needs_you" }
        : unseen.length > 0 ? { words: "Is this yours?", tone: "needs_you" } : secret ? { words: usedAt === null ? "Never used" : `Used ${whenWords(usedAt, now)}`, tone: "info" } : undefined,
      control: (
        <>
          {unseen.length > 0 && <button type="button" className="secondary" data-testid="variable-accept" aria-label={`Accept ${name}`} onClick={() => ask(Promise.all(unseen.map(({ server }) => client.at(server.key).acceptVariable(id))))}>Yes</button>}
          <button type="button" className="secondary" data-testid="variable-replace" aria-label={`${onlyReplace ? "Replace" : "Edit"} ${name}`} onClick={() => start({ do: "change", variable })}>{onlyReplace ? "Replace" : "Edit"}</button>
          {several && <button type="button" className="icon-button" data-testid="variable-servers" aria-label={`Servers with ${name}`} title="Servers" onClick={() => start({ do: "servers", variable })}><Icon name="server" /></button>}
          <button type="button" className="icon-button" data-testid="variable-remove" aria-label={`Delete ${name}`} title="Delete" onClick={() => start({ do: "remove", variable })}><Icon name="remove" /></button>
        </>
      ),
    };
  };

  // By name, and the secrets first.
  const visible = (project === undefined ? all : all.filter((variable) => variable.project === null || choiceOf(choices, variable)?.key === project)).toSorted((a, b) => Number(a.kind === "plain") - Number(b.kind === "plain"));
  const away = onlyAway(several ? servers : [home], all, shared).filter(({ server }) => several || server !== home);
  const problem = failed || [...[...problems].map(([key, problem]) => (several ? `${serverName(servers.find((server) => server.key === key))}: ${problem}` : problem)), ...(unread ? [`ADE can't tell which computers have a copy. ${unread}`] : [])].join(". ");
  const uses = servers.flatMap(({ key }) => (answers.get(key)?.uses ?? []).map((use) => ({ key, use }))).sort((a, b) => b.use.at - a.use.at).slice(0, MOST_USES);
  const programs = answers.get("")?.programs;
  const sections: Section[] = [
    {
      title: "", rows: visible.map(row),
      note: (
        <>
          {problem ? <p className="settings-note">{problem} <button type="button" className="quiet-button" onClick={() => { setFailed(""); load(); }}>Try again</button></p>
            : answers.size === 0 ? <p className="settings-note">{home.state === "ready" ? "Loading" : awayWords(home)}</p>
            : all.length === 0 ? <p className="settings-note">There are none yet. Add one here, or type it when an agent asks for it.</p>
            : visible.length === 0 && <p className="settings-note">This project has none.</p>}
          {away.map(({ server, count }) => (
            <p key={server.key} className="settings-note" data-testid="variable-away">{isClient(server) ? `${serverName(server)} only controls other computers` : server.state === "offline" || server.state === "refused" ? awayWords(server) : `${serverName(server)} is not connected`}. {count === 0 ? "What is only there is not in this list." : `${count === 1 ? "1 variable is" : `${count} variables are`} only there, and nobody else knows ${count === 1 ? "its name" : "their names"}.`}</p>
          ))}
          <p className="settings-note" role="status" data-testid="variable-done">{done}</p>
        </>
      ),
    },
    ...lostServers(all, shared, book.names).map(({ id, name, secrets, gone, unnamed, ids }): Section => ({
      title: `Replace these: ${serverName({ name })} still knows them`,
      rows: [
        ...secrets.map(({ variable, replaced }): Row => ({
          id: `lost-${id}-${variable.key}`, testId: "lost-row", dataName: variable.name, name: variable.name, icon: <Icon name="lock" />, about: `Secret for ${where(variable)}. ${replaced ? "It has a new value now" : "Make a new one where it came from, and cancel the old one"}`,
          state: replaced ? { words: "Replaced", tone: "allowed" } : undefined,
          control: !replaced && <button type="button" className="secondary" data-testid="lost-replace" aria-label={`Replace ${variable.name}`} onClick={() => start({ do: "change", variable })}>Replace</button>,
        })),
        ...gone.map((one, i): Row => ({ id: `lost-${id}-gone-${i}`, testId: "lost-row", dataName: one, name: one, icon: <Icon name="lock" />, about: "No other server has it. Cancel it where it came from" })),
      ],
      note: (
        <p className="settings-note" data-testid="lost-server">
          {unnamed > 0 && `${unnamed === 1 ? "1 more variable was" : `${unnamed} more variables were`} only there, and nobody else knows ${unnamed === 1 ? "its name" : "their names"}. `}
          <button type="button" className="quiet-button" data-testid="lost-hide" onClick={() => ask(takeAway(ids.map((variable) => ({ id: variable, machine: id }))))}>Hide this list</button>
        </p>
      ),
    })),
    {
      title: "Recent use",
      rows: uses.map(({ key, use }, i) => ({
        id: `use-${i}`, testId: "variable-use", name: use.command, icon: use.agent === "" ? <Icon name="terminal" /> : <AgentIcon name={agentName(use.agent, key)} icon={client.at(key).agents()?.find(({ id }) => id === use.agent)?.icon} />,
        about: [use.agent === "" ? `In a terminal${on(key)}, with ${list(use.names)}` : `${agentName(use.agent, key)}${on(key)} used ${list(use.names)}`, use.exitCode === null ? "ended early" : use.exitCode !== 0 && `exit ${use.exitCode}`].filter(Boolean).join(", "),
        state: { words: whenWords(use.at, now), tone: "info" },
        control: sessions.some(({ id }) => id === use.sessionId) && <button type="button" className="secondary" onClick={() => openSession(use.sessionId)}>Open session</button>,
      })),
      note: <p className="settings-note">{answers.size > 0 && uses.length === 0 && "No command used a secret yet. "}{PROMISE} So use test values only.</p>,
    },
    {
      title: "In your own terminal", rows: servers.flatMap(({ key, state }) => (state === "ready" ? (allowed.get(key) ?? []) : []).map((run) => ({
        id: `allowed-${key}-${run.id}`, testId: "allowed-run", name: run.command, icon: <Icon name="terminal" />, about: `May run again in ${shown(run.folder)}${on(key)} with ${list(run.names)}, ${run.environment}`,
        control: <button type="button" className="secondary" data-testid="allowed-stop" aria-label={`Ask again before ${run.command}`} onClick={() => ask(client.at(key).forgetRun(run.id))}>Stop allowing</button>,
      }))),
      note: programs !== undefined && <TerminalHelp programs={programs} />,
    },
  ];
  return (
    <>
      <PageView
        name="Environment" about={several ? "Type a value once, then choose the projects and servers that can use it." : "Type a value once, then choose which projects can use it."} testId="variables-page"
        action={<button type="button" className="primary with-icon" data-testid="variable-add" disabled={!isReady} onClick={() => start({ do: "add" })}><Icon name="plus" />Add variable</button>}
      >
        <div className="filters">
          <div role="group" aria-label="Projects">{filter(undefined, "All")}{choices.map(({ key, name }) => filter(key, name))}</div>
          <button type="button" className="quiet-button with-icon" data-testid="variable-import" disabled={!isReady} onClick={() => start({ do: "import" })}><Icon name="download" />Import .env</button>
        </div>
        {sections.map((section) => <SectionView key={section.title} section={section} />)}
      </PageView>
      {open && isReady && <VariableDialogs open={open} book={book} first={project ?? choices[0]?.key ?? null} close={() => setOpen(undefined)} finish={finish} />}
    </>
  );
}

const COMMANDS = [["ade run -- pnpm db:migrate", "Runs a command with the secrets of this project. ADE asks you first"], ["ade secret set DATABASE_URL", "Asks for a new secret, and hides what you type"]] as const;
/** In quotes for a shell. */
const quoted = (text: string) => `'${text.replaceAll("'", "'\\''")}'`;

function TerminalHelp({ programs }: { programs: string }) {
  const [copied, setCopied] = useState(false);
  // Last, so that nothing in that folder can take the place of another program.
  const line = `export PATH="$PATH":${quoted(programs)}`;
  return (
    <div className="terminal-help" data-testid="terminal-help">
      <dl>{COMMANDS.map(([command, about]) => <div key={command}><dt>{command}</dt><dd>{about}</dd></div>)}</dl>
      <p className="settings-note">Your shell finds <span className="code-order">ade</span> after you add this line to its settings, such as <span className="code-order">~/.zshrc</span>. ADE doesn't change that file.</p>
      <div className="terminal-line">
        <code className="copy-path code-order">{shown(line)}</code>
        <button type="button" className="secondary" data-testid="terminal-copy" onClick={() => setCopied(copyText(line))}>{copied ? "Copied" : "Copy"}</button>
      </div>
      <p className="settings-note">The command gets no input, and its output comes back without the values. A program of an agent can also ask for this, so look at each command before you allow it.</p>
    </div>
  );
}
