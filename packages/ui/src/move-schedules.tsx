import type { Scheduled, Server } from "@ade/client";
import { useEffect, useRef, useState, type ReactNode } from "react";
import { AgentIcon } from "./agent-icon.tsx";
import { client, useServers } from "./core.ts";
import { firstFit, movedSchedule, type Fits } from "./cut-off-words.ts";
import { Dialog } from "./dialog.tsx";
import { Icon } from "./icons.tsx";
import { Menu } from "./menu.tsx";
import { shown, words } from "./page.tsx";
import { many, timesWords } from "./schedule-words.ts";
import { isClient, serverName } from "./server-words.ts";

// Takes the schedules of a computer that goes to other servers, from the mockups 30 and 36. Everything that one may do
// stands in its row, because its text and its commands come from the old server. docs/removing.md is the contract.

const HERE = Intl.DateTimeFormat().resolvedOptions().timeZone;

/** What each server lacks for each schedule. */
function useFits(schedules: readonly Scheduled[], servers: readonly Server[], lost: boolean): ReadonlyMap<string, Fits> {
  const [all, setAll] = useState<ReadonlyMap<string, Fits>>(new Map());
  const keys = servers.map(({ key }) => key).join("\n");
  const ids = schedules.map(({ id }) => id).join("\n");
  useEffect(() => {
    let on = true;
    const put = (id: string, key: string, missing: string[]) => { if (on) setAll((now) => new Map(now).set(id, new Map(now.get(id)).set(key, missing))); };
    for (const one of schedules) for (const { key } of servers) {
      client.at(key).checkSetup(movedSchedule(one, lost).setup).then(({ missing }) => put(one.id, key, missing.map((gap) => gap.words)), (error: unknown) => put(one.id, key, [words(error)]));
    }
    return () => void (on = false);
  }, [keys, ids]);
  return all;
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
  /** These are on another server, or paused, or the user leaves them. */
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
    return target === null ? [] : (fitsOf(id).get(target) ?? []);
  };
  const going = schedules.filter(({ id }) => targetOf(id) !== null);
  const name = shown(from.name);

  const moveOne = async (one: Scheduled, target: string) => {
    const old = client.at(from.key);
    // Never both at once. When the other one doesn't take it, this one goes on.
    if (!lost) await old.pauseSchedule(one.id, true);
    try {
      await client.at(target).saveSchedule(null, movedSchedule(one, lost));
    } catch (error) {
      const back = lost || await old.pauseSchedule(one.id, false).then(() => true, () => false);
      throw new Error(`${shown(one.name)} could not be moved. ${words(error)}${back ? "" : `. It is paused on ${name}`}`);
    }
  };
  const run = (what: "move" | "pause", work: (one: Scheduled) => Promise<unknown>) => {
    setBusy(what);
    setProblem("");
    void (async () => {
      const ready: string[] = [];
      try {
        for (const one of schedules) {
          await work(one);
          ready.push(one.id);
        }
        left(ready);
        done();
      } catch (error) {
        left(ready);
        setProblem(words(error));
        setBusy(undefined);
      }
    })();
  };
  const move = () => run("move", async (one) => {
    const target = targetOf(one.id);
    if (target !== null) await moveOne(one, target);
    // The user wants it to end with that server, and a retired one would go on with it.
    else if (!lost) await client.at(from.key).pauseSchedule(one.id, true);
  });
  const stop = () => (lost ? (left(schedules.map(({ id }) => id)), done()) : run("pause", (one) => client.at(from.key).pauseSchedule(one.id, true)));
  const both = schedules.length === 1 ? "it" : schedules.length === 2 ? "both" : "all";
  return (
    <Dialog name="move-schedules" title="Move its schedules" about={`${many(schedules.length, "schedule")} ${lost ? "ran" : schedules.length === 1 ? "runs" : "run"} on ${name}`} close={() => { if (!busy) close(); }}>
      <ul className="import-rows move-rows" data-testid="move-rows">
        {schedules.map((one) => <MoveRow key={one.id} one={one} servers={servers} lost={lost} target={targetOf(one.id)} gaps={gapsOf(one.id)} none={servers.length === 0 ? undefined : noneWords(fitsOf(one.id), servers)} disabled={busy !== undefined} pick={(key) => setChosen(new Map(chosen).set(one.id, key))} />)}
      </ul>
      <ul className="facts">
        {lost ? <li className="warn"><Icon name="alert" /><span>If {name} is still running somewhere, it may run these, too.</span></li>
          : <li><Icon name="pause" /><span>On {name} they are paused first, so that none runs twice, and those that you don't move, too. Their history stays there.</span></li>}
        {lost && <li><Icon name="shield" /><span>No rights come along, because {name} could have changed them: no commands without asking, and no edits without asking. You can add them under Edit.</span></li>}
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

/** Why no server can take it, of the first one that could be asked. */
function noneWords(fits: Fits, servers: readonly Server[]): string | undefined {
  if (servers.some(({ key }) => fits.get(key) === undefined || fits.get(key)!.length === 0)) return undefined;
  const [first] = servers;
  return `No other server has everything for it. ${serverName(first)}: ${fits.get(first!.key)!.join(". ")}`;
}

function MoveRow({ one, servers, lost, target, gaps, none, disabled, pick }: { one: Scheduled; servers: readonly Server[]; lost: boolean; target: string | null; gaps: string[]; none: string | undefined; disabled: boolean; pick: (key: string | null) => void }) {
  const { setup, commands } = one;
  const server = servers.find(({ key }) => key === target);
  return (
    <li data-testid="move-row" data-name={one.name}>
      <AgentIcon name={setup.agent.name} icon={undefined} />
      <div className="move-about">
        <p className="cut">{shown(one.name)}</p>
        <small>{timesWords(one.when, one.zone, HERE)}, {shown(setup.agent.name)} in {shown(setup.project.name)}</small>
        <details>
          <summary className="cut" data-testid="move-see">{shown(setup.text).trim().split("\n")[0] || "It has no task"}</summary>
          <p className="move-text" data-testid="move-text" tabIndex={0} role="group" aria-label="The task">{shown(setup.text)}</p>
        </details>
        {!lost && setup.permission === "edits" && <small data-testid="move-edits">Edits files in its copy without asking</small>}
        {!lost && commands.length > 0 && <small data-testid="move-commands">Runs without asking: {commands.map(({ command, names }) => <code key={JSON.stringify([command, names])} className="code-order">{shown(command)}{names.length > 0 && ` with ${names.map(shown).join(", ")}`}</code>)}</small>}
        {(gaps.length > 0 || (target === null && none)) && <small className="warning" data-testid="move-gaps">{gaps.length > 0 ? shown(gaps.join(". ")) : shown(none!)}</small>}
      </div>
      <Menu testId="move-to" label={`Where ${shown(one.name)} goes`} className="secondary" disabled={disabled} end button={<span className="cut">{server ? serverName(server) : "Don't move"}</span>}>
        {(close) => (
          <div role="menu" aria-label="Servers" className="menu-items">
            {[...servers.map(({ key, name }) => ({ key: key as string | null, name: shown(name) })), { key: null, name: "Don't move" }].map(({ key, name }) => (
              <button key={String(key)} type="button" role="menuitemradio" aria-checked={key === target} data-testid="move-choice" data-name={name} onClick={() => { close(); pick(key); }}><span>{name}</span>{key === target && <Icon name="check" />}</button>
            ))}
          </div>
        )}
      </Menu>
    </li>
  );
}
