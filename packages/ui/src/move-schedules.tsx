import { wasRefused, type Schedule, type Scheduled, type Server } from "@ade/client";
import { useEffect, useRef, useState, type ReactNode } from "react";
import { AgentIcon } from "./agent-icon.tsx";
import { nameWithKey } from "./backup-names.ts";
import { client, useServers } from "./core.ts";
import { firstFit, movedSchedule, staysWords, taskWords, type Fit, type Fits } from "./cut-off-words.ts";
import { Dialog } from "./dialog.tsx";
import { Icon } from "./icons.tsx";
import { Menu } from "./menu.tsx";
import { shown, words } from "./page.tsx";
import { limitWords, many, timesWords } from "./schedule-words.ts";
import { isClient } from "./server-words.ts";

// Takes the schedules of a computer that goes to other servers, from the mockups 30 and 36. Everything that one may do
// stands in its row, because its text and its commands come from the old server. docs/removing.md is the contract.

const HERE = Intl.DateTimeFormat().resolvedOptions().timeZone;

/** What each server has and lacks for each schedule. Each is asked once. */
function useFits(schedules: readonly Scheduled[], servers: readonly Server[], lost: boolean): ReadonlyMap<string, Fits> {
  const [all, setAll] = useState<ReadonlyMap<string, Fits>>(new Map());
  const asked = useRef(new Set<string>());
  const on = useRef(true);
  useEffect(() => {
    on.current = true;
    return () => void (on.current = false);
  }, []);
  const pairs = schedules.flatMap((one) => servers.map(({ key }) => ({ one, key, pair: `${key} ${one.id}` })));
  useEffect(() => {
    const put = (id: string, key: string, fit: Fit) => { if (on.current) setAll((now) => new Map(now).set(id, new Map(now.get(id)).set(key, fit))); };
    for (const { one, key, pair } of pairs) {
      if (asked.current.has(pair)) continue;
      asked.current.add(pair);
      // The sign-in stays where it is.
      const stays = staysWords(one);
      if (stays !== undefined) {
        put(one.id, key, { missing: [stays], folder: null, agent: null });
        continue;
      }
      client.at(key).checkSetup(movedSchedule(one, lost).setup).then(
        ({ missing, folder, agent }) => put(one.id, key, { missing: missing.map((gap) => gap.words), folder, agent }),
        (error: unknown) => put(one.id, key, { missing: [words(error)], folder: null, agent: null }));
    }
  }, [pairs.map(({ pair }) => pair).join("\n")]);
  return all;
}

/** A schedule that was sent to another server, and nobody knows whether it arrived. `before`: what was there already. */
type Sent = { key: string; before: ReadonlySet<string> };
async function hasArrived({ key, before }: Sent, { name, setup }: Schedule): Promise<boolean> {
  const { schedules } = await client.at(key).schedules();
  return schedules.some((one) => !before.has(one.id) && one.name === name && one.setup.text === setup.text);
}

export function MoveSchedules({ from, schedules, lost, more, first = false, left, done, close }: {
  /** The old server. Nobody can pause anything there when it is lost. */
  from: { key: string; name: string };
  schedules: Scheduled[];
  lost: boolean;
  /** What else the user should know. */
  more?: ReactNode;
  /** Something has to be done before, so nothing can be moved yet. */
  first?: boolean;
  /** Called after each one: these are on another server, or paused, or the user leaves them. */
  left: (ids: string[]) => void;
  /** None is left. */
  done: () => void;
  close: () => void;
}) {
  const servers = useServers().filter((server) => server.key !== from.key && server.state === "ready" && !isClient(server));
  const fits = useFits(schedules, servers, lost);
  /** What the user chose. Null: it stays. */
  const [chosen, setChosen] = useState<ReadonlyMap<string, string | null>>(new Map());
  const [busy, setBusy] = useState<"move" | "pause">();
  const [problem, setProblem] = useState("");
  const cancel = useRef<HTMLButtonElement>(null);
  useEffect(() => cancel.current?.focus(), []);
  const fitsOf = (id: string): Fits => fits.get(id) ?? new Map();
  const isAsking = schedules.some(({ id }) => servers.some(({ key }) => !fitsOf(id).has(key)));
  const targetOf = (id: string): string | null => {
    const own = chosen.get(id);
    return own !== undefined && (own === null || servers.some(({ key }) => key === own)) ? own : firstFit(servers, fitsOf(id));
  };
  const gapsOf = (id: string): string[] => {
    const target = targetOf(id);
    return target === null ? [] : (fitsOf(id).get(target)?.missing ?? []);
  };
  const going = schedules.filter(({ id }) => targetOf(id) !== null);
  const name = shown(from.name);
  /** Two servers can have the same name. */
  const nameOf = (server: Server | undefined) => (server ? shown(nameWithKey(server.id ?? "", server.name, servers)) : "the other server");

  /** Those that this dialog stopped, or may have. */
  const stopped = useRef(new Set<string>());
  const sent = useRef(new Map<string, Sent>());
  /** So that it never runs twice. Another app can have moved it while this dialog was open. */
  const stopOld = async (one: Scheduled) => {
    const old = client.at(from.key);
    if (!stopped.current.has(one.id)) {
      const elsewhere = new Error(`${shown(one.name)} was not moved. It is paused on ${name} by now, or gone from there. Somebody can have moved it already. To go on without it, choose "Don't move"`);
      const now = (await old.schedules()).schedules.find(({ id }) => id === one.id);
      if (!now || now.paused !== null) throw elsewhere;
      stopped.current.add(one.id);
      try {
        if ((await old.pauseSchedule(one.id, true)).changed !== false) return;
      } catch (error) {
        throw new Error(`${shown(one.name)} was not moved. ${words(error)}. It may be paused on ${name} now`);
      }
      stopped.current.delete(one.id);
      throw elsewhere;
    }
    await old.pauseSchedule(one.id, true);
  };
  const moveOne = async (one: Scheduled, target: string) => {
    const moved = movedSchedule(one, lost);
    const earlier = sent.current.get(one.id);
    if (earlier && await hasArrived(earlier, moved)) return;
    const before = new Set((await client.at(target).schedules()).schedules.map(({ id }) => id));
    if (!lost) await stopOld(one);
    try {
      await client.at(target).saveSchedule(null, moved);
    } catch (error) {
      if (wasRefused(error)) {
        // It is not there, so the old one goes on.
        const back = lost || await client.at(from.key).pauseSchedule(one.id, false).then(() => stopped.current.delete(one.id), () => false);
        throw new Error(`${shown(one.name)} could not be moved. ${words(error)}${back ? "" : `. It is paused on ${name}`}`);
      }
      const now: Sent = { key: target, before };
      sent.current.set(one.id, now);
      if (await hasArrived(now, moved).catch(() => false)) return;
      throw new Error(`Nobody knows whether ${shown(one.name)} arrived on ${nameOf(servers.find(({ key }) => key === target))}. ${words(error)}.${lost ? "" : ` It stays paused on ${name}, so that it never runs twice.`} Move looks again`);
    }
  };
  /** `work` says whether this one is done with. */
  const run = (what: "move" | "pause", work: (one: Scheduled) => Promise<boolean>) => {
    setBusy(what);
    setProblem("");
    void (async () => {
      let rest = 0;
      try {
        for (const one of schedules) {
          // At once: the app can end in the middle.
          if (await work(one)) left([one.id]);
          else rest++;
        }
        if (rest === 0) return done();
      } catch (error) {
        setProblem(words(error));
      }
      setBusy(undefined);
    })();
  };
  const move = () => run("move", async (one) => {
    const target = targetOf(one.id);
    if (target !== null) await moveOne(one, target);
    // Nobody else has it any more, so it stays in the list until the user says that it can go.
    else if (lost) return chosen.get(one.id) === null;
    // The user wants it to end with that server, and a retired one would go on with it.
    else await client.at(from.key).pauseSchedule(one.id, true);
    return true;
  });
  const stop = () => (lost ? (left(schedules.map(({ id }) => id)), done()) : run("pause", async (one) => (await client.at(from.key).pauseSchedule(one.id, true), true)));
  const both = schedules.length === 1 ? "it" : schedules.length === 2 ? "both" : "all";
  return (
    <Dialog name="move-schedules" title="Move its schedules" about={`${many(schedules.length, "schedule")} ${lost ? "ran" : schedules.length === 1 ? "runs" : "run"} on ${name}`} close={() => { if (!busy) close(); }}>
      <ul className="import-rows move-rows" data-testid="move-rows">
        {schedules.map((one) => <MoveRow key={one.id} one={one} servers={servers} nameOf={nameOf} lost={lost} target={targetOf(one.id)} fit={fitsOf(one.id).get(targetOf(one.id) ?? "none")} none={servers.length === 0 ? undefined : noneWords(fitsOf(one.id), servers, nameOf)} disabled={busy !== undefined} pick={(key) => setChosen(new Map(chosen).set(one.id, key))} />)}
      </ul>
      <ul className="facts">
        {lost ? <li className="warn"><Icon name="alert" /><span>If {name} is still running somewhere, it may run these, too.</span></li>
          : <li><Icon name="pause" /><span>On {name} they are paused first, so that none runs twice, and those that you don't move, too. Their history stays there.</span></li>}
        {lost && <li><Icon name="shield" /><span>No rights come along, because {name} could have changed them: no apps, no commands without asking, and no edits without asking. You can add them under Edit.</span></li>}
        {servers.length === 0 && <li className="warn"><Icon name="alert" /><span>No other server is connected.</span></li>}
        {more}
      </ul>
      {first && <p className="form-note">Stop trusting {name} first.</p>}
      <p className="dialog-error" role="alert" data-testid="move-problem">{problem}</p>
      <div className="dialog-actions">
        <button ref={cancel} type="button" className="refuse apart" disabled={busy !== undefined} onClick={close}>Back</button>
        <button type="button" className="secondary" data-testid="move-none" disabled={busy !== undefined} onClick={stop}>{busy === "pause" ? "Pausing" : lost ? `Don't move ${schedules.length === 1 ? "it" : "them"}` : `Pause ${both}`}</button>
        <button type="button" className="primary" data-testid="move-now" disabled={busy !== undefined || first || isAsking || going.length === 0 || going.some(({ id }) => gapsOf(id).length > 0)} onClick={move}>{busy === "move" ? "Moving" : isAsking ? "Looking" : `Move ${going.length === schedules.length || going.length === 0 ? both : going.length}`}</button>
      </div>
    </Dialog>
  );
}

type NameOf = (server: Server | undefined) => string;
/** Why no server can take it, of the one that lacks the least. */
function noneWords(fits: Fits, servers: readonly Server[], nameOf: NameOf): string | undefined {
  const [first] = servers.map((server) => ({ server, missing: fits.get(server.key)?.missing ?? [] })).sort((a, b) => a.missing.length - b.missing.length);
  return first && first.missing.length > 0 ? `No other server has everything for it. ${nameOf(first.server)}: ${first.missing.join(". ")}` : undefined;
}

/** The apps by their names, because what their tools may do is on the page of each app. */
const appWords = ({ apps }: Scheduled["setup"]): string => (apps === null ? "all apps of the project there" : apps.map(({ app, account }) => `${shown(app)}${account ? ` (${shown(account)})` : ""}`).join(", "));

function MoveRow({ one, servers, nameOf, lost, target, fit, none, disabled, pick }: { one: Scheduled; servers: readonly Server[]; nameOf: NameOf; lost: boolean; target: string | null; /** What the chosen one says. */ fit: Fit | undefined; none: string | undefined; disabled: boolean; pick: (key: string | null) => void }) {
  const { setup, commands } = one;
  const server = servers.find(({ key }) => key === target);
  const gaps = fit?.missing ?? [];
  const task = taskWords(setup.text);
  const agent = server && client.server(server.key)?.agents()?.find(({ id }) => id === fit?.agent);
  return (
    <li data-testid="move-row" data-name={one.name}>
      <AgentIcon name={setup.agent.name} icon={undefined} />
      <div className="move-about">
        <p className="cut">{shown(one.name)}</p>
        <small>{timesWords(one.when, one.zone, HERE)}, {shown(setup.agent.name)} in {shown(setup.project.name)}</small>
        <details>
          <summary data-testid="move-see"><span className="cut">{shown(task.first)}</span>{task.more && <span className="move-more"> {task.more}</span>}</summary>
          <p className="move-text" data-testid="move-text" tabIndex={0} role="group" aria-label="The task">{shown(setup.text)}</p>
        </details>
        {fit?.folder && <small data-testid="move-where">There: {agent ? shown(agent.name) : shown(fit.agent ?? setup.agent.name)} in <code className="code-order">{shown(fit.folder)}</code></small>}
        <small data-testid="move-limits">{limitWords(one)}</small>
        {!lost && setup.apps?.length !== 0 && <small data-testid="move-apps">Uses {appWords(setup)}</small>}
        {!lost && setup.permission === "edits" && <small data-testid="move-edits">Edits files in its copy without asking</small>}
        {!lost && commands.length > 0 && <small data-testid="move-commands">Runs without asking: {commands.map(({ command, names }) => <code key={JSON.stringify([command, names])} className="code-order">{shown(command)}{names.length > 0 && ` with ${names.map(shown).join(", ")}`}</code>)}</small>}
        {one.when.kind === "request" && <small data-testid="move-request">There it has another address, and needs a new key</small>}
        {(gaps.length > 0 || (target === null && none)) && <small className="warning" data-testid="move-gaps">{gaps.length > 0 ? shown(gaps.join(". ")) : shown(none!)}</small>}
      </div>
      <Menu testId="move-to" label={`Where ${shown(one.name)} goes`} className="secondary" disabled={disabled} end button={<span className="cut">{server ? nameOf(server) : "Don't move"}</span>}>
        {(close) => (
          <div role="menu" aria-label="Servers" className="menu-items">
            {[...servers.map((one) => ({ key: one.key as string | null, name: nameOf(one) })), { key: null, name: "Don't move" }].map(({ key, name }) => (
              <button key={String(key)} type="button" role="menuitemradio" aria-checked={key === target} data-testid="move-choice" data-name={name} onClick={() => { close(); pick(key); }}><span>{name}</span>{key === target && <Icon name="check" />}</button>
            ))}
          </div>
        )}
      </Menu>
    </li>
  );
}
