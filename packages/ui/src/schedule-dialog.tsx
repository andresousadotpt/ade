import type { Allowed, FoundSetup, SavedSetup, Schedule, Server, Setup, StartsWhen } from "@ade/client";
import { useEffect, useState, type FormEvent, type ReactNode } from "react";
import { client, serverByKey } from "./core.ts";
import { Dialog } from "./dialog.tsx";
import { Icon } from "./icons.tsx";
import { checkKeys } from "./key-check.ts";
import { Menu } from "./menu.tsx";
import { shown, words } from "./page.tsx";
import { Choice } from "./schedule-choice.tsx";
import { AskNote, isWhole, newNews, NewsFields, RequestNote } from "./schedule-event.tsx";
import { appsWords, DAYS, endWords, EVERY, isEvent, LIMITS, many, momentWords } from "./schedule-words.ts";
import { serverName } from "./server-words.ts";
import { Gaps, PERMISSIONS } from "./setup-menus.tsx";
import { aboutSetup, useSetups } from "./setups.ts";
import type { At } from "./use-schedules.ts";

// Makes or changes a schedule. docs/schedules.md is the contract. Everything that it may do alone stands here.

const DAY = 86_400_000;
const HERE = Intl.DateTimeFormat().resolvedOptions().timeZone;
const ENDS = [["In 30 days", 30], ["In 90 days", 90], ["In a year", 365], ["Never", null]] as const;
const two = (n: number) => String(n).padStart(2, "0");
type Part = Omit<Schedule, "setup" | "name">;
const KINDS = [["days", "On days"], ["hours", "Every few hours"], ["news", "At GitHub or GitLab"], ["request", "On a request"]] as const;
const startOf = (kind: StartsWhen["kind"]): StartsWhen => ({ days: NEW.when, hours: { kind: "hours", every: 2, minute: 0 } as const, news: newNews(), request: { kind: "request" } as const })[kind];
const NEW: Part = { when: { kind: "days", days: [0, 1, 2, 3, 4], at: "07:00" }, zone: HERE, missed: "skip", commands: [], minutes: 30, dayRuns: 24, dayMinutes: 60, ends: null };

/** The setup as the schedule keeps it. */
const plain = ({ name, server, project, agent, options, model, worktree, permission, text, apps, variables }: Setup): Setup => ({ name, server, project, agent, options, model, worktree, permission, text, apps, variables });

const Field = ({ name, children }: { name: string; children: ReactNode }) => <div className="schedule-field"><span>{name}</span>{children}</div>;

/** What the setup is on that server, and the secrets that a run there can ask for. */
function useFound(server: string | undefined, setup: Setup | undefined, turn: number): { found?: FoundSetup; secrets?: string[]; problem?: string } {
  const key = setup && server !== undefined ? `${server} ${turn} ${JSON.stringify(setup)}` : undefined;
  const [known, setKnown] = useState<{ key: string; found?: FoundSetup; secrets?: string[]; problem?: string }>();
  useEffect(() => {
    if (key === undefined) return;
    let on = true;
    const at = client.at(server!);
    void (async () => {
      const found = await at.checkSetup(setup!);
      if (on) setKnown({ key, found });
      if (found.folder === null) return;
      const [{ variables: names }, { variables }] = await Promise.all([at.setupChoices(found.folder), at.variables()]);
      const secrets = names.filter((name) => variables.some((one) => one.name === name && one.kind === "secret"));
      if (on) setKnown({ key, found, secrets });
    })().catch((error: unknown) => on && setKnown({ key, problem: words(error) }));
    return () => void (on = false);
  }, [key]);
  return known && known.key === key ? known : {};
}

/** The next times, from the server that will use them. */
function useNext(server: string | undefined, when: StartsWhen, zone: string): { next?: number[]; problem?: string } {
  const key = `${server} ${JSON.stringify([when, zone])}`;
  const [known, setKnown] = useState<{ key: string; next?: number[]; problem?: string }>();
  useEffect(() => {
    if (server === undefined || isEvent(when)) return;
    let on = true;
    client.at(server).nextTimes(when, zone).then((next) => on && setKnown({ key, next }), (error: unknown) => on && setKnown({ key, problem: words(error) }));
    return () => void (on = false);
  }, [key]);
  return known?.key === key ? known : {};
}

export function ScheduleDialog({ at, servers, first, close, saved }: {
  /** Undefined for a new one. */
  at: At | undefined;
  servers: Server[];
  /** The server that is open. */
  first: string | undefined;
  close: () => void;
  /** With null when it was deleted. */
  saved: (server: string, id: string | null) => Promise<void>;
}) {
  const old = at?.one;
  const { setups } = useSetups();
  const [picked, setPicked] = useState<SavedSetup>();
  const setup = picked ? plain(picked) : old && plain(old.setup);
  const ready = servers.filter(({ state }) => state === "ready");
  const ownOf = (one: SavedSetup) => (one.server ? ready.find(({ id }) => id === one.server!.machine)?.key : undefined);
  const [chosen, setServer] = useState<string | undefined>(at?.server.key ?? first);
  const key = chosen ?? (ready.length === 1 ? ready[0]!.key : undefined);
  const server = key === undefined ? undefined : serverByKey(key);
  const [name, setName] = useState(old?.name ?? "");
  const [named, setNamed] = useState(old !== undefined);
  const [part, setPart] = useState<Part>(() => (old ? { when: old.when, zone: old.zone, missed: old.missed, commands: old.commands, minutes: old.minutes, dayRuns: old.dayRuns, dayMinutes: old.dayMinutes, ends: old.ends } : { ...NEW, ends: Date.now() + 90 * DAY }));
  const [endsIn, setEndsIn] = useState<number | null | undefined>(old ? undefined : 90);
  const [turn, setTurn] = useState(0);
  const { found, secrets, problem: unfound } = useFound(key, setup, turn);
  const { next, problem: noTimes } = useNext(key, part.when, part.zone);
  const [step, setStep] = useState<"saving" | "sure" | "deleting">();
  const [problem, setProblem] = useState("");
  const busy = step === "saving" || step === "deleting";
  const change = (more: Partial<Part>) => {
    setProblem("");
    setPart((now) => ({ ...now, ...more }));
  };
  const fail = (error: unknown) => {
    setStep(undefined);
    setProblem(words(error));
  };
  const save = (event: FormEvent) => {
    event.preventDefault();
    if (busy || !setup || key === undefined) return;
    const { when } = part;
    const commands = isEvent(when) ? [] : part.commands.filter(({ command }) => command.trim() !== "");
    setProblem("");
    setStep("saving");
    checkKeys(commands.map(({ command }) => command), { folder: found?.folder ?? setup.project.path, server: key }, shown(setup.project.name), (clean) => {
      const schedule: Schedule = { ...part, when: when.kind === "news" ? { ...when, project: when.project.trim() } : when, name: name.trim(), setup, commands: commands.map((one) => ({ ...one, command: clean(one.command) })) };
      client.at(key).saveSchedule(old?.id ?? null, schedule).then((id) => saved(key, id)).catch(fail);
    }, () => setStep(undefined));
  };
  const remove = () => {
    if (step !== "sure") return setStep("sure");
    setStep("deleting");
    client.at(at!.server.key).removeSchedule(old!.id).then(() => saved(at!.server.key, null)).catch(fail);
  };
  const { when } = part;
  const about = (one: SavedSetup) => aboutSetup(one, servers);
  const gaps = unfound !== undefined ? [{ what: "server" as const, words: unfound }] : (found?.missing ?? []);
  const nobody = setups?.length === 0 && !old;
  return (
    <Dialog name="schedule-form" wide title={old ? "Edit this schedule" : "New schedule"} about="Starts a saved setup at set times or when something happens, also when this app is closed" close={() => { if (!busy) close(); }}>
      {nobody ? (
        <p className="form-note" data-testid="schedule-no-setup">A schedule needs a saved setup. Open a new session, fill in the form, and choose <b>Setups</b>, <b>Save as a setup</b>.</p>
      ) : (
        <form className="variable-form schedule-form" onSubmit={save}>
          <div className="schedule-two">
            <Field name="Setup">
              <Choice
                testId="schedule-setup" label="Setup" disabled={busy || setups === undefined} value={picked?.id ?? ""} text={picked ? shown(picked.name) : old ? `${shown(old.setup.name)}, as it was saved` : "Choose a setup"}
                options={[...(old ? [{ value: "", name: old.setup.name, about: "As it was when you saved this schedule" }] : []), ...(setups ?? []).map((one) => ({ value: one.id, name: one.name, about: about(one) }))]}
                pick={(id) => {
                  const one = setups!.find((setup) => setup.id === id);
                  setPicked(one);
                  setProblem("");
                  if (one && !named) setName(one.name);
                  if (one && !old) setServer(ownOf(one) ?? chosen);
                }}
              />
            </Field>
            <Field name="Server">
              <Choice testId="schedule-server-pick" label="Server" disabled={busy || old !== undefined} value={key} text={server ? serverName(server) : "Choose a server"} options={ready.map((one) => ({ value: one.key, name: one.name }))} pick={setServer} />
            </Field>
          </div>
          {setup && (
            <>
              <p className="schedule-text" data-testid="schedule-text" tabIndex={0} role="group" aria-label="The task">{shown(setup.text) || "This setup has no task."}</p>
              <p className="form-note">{shown(setup.agent.name)}{setup.model ? `, ${shown(setup.model)}` : ""}. {setup.permission === "edits" && !isEvent(when) ? "Edits files in its copy without asking" : PERMISSIONS[0]!.title}. Later changes of the setup don't count here.</p>
              <p className="form-note" data-testid="schedule-where">Project: <b className="code-order">{shown(setup.project.name)}</b>. {appsWords(setup, isEvent(when))}.</p>
            </>
          )}
          <Gaps gaps={gaps} again={{ title: "Try again", act: () => setTurn(turn + 1) }} />
          <label>Name<input type="text" className="value-field" data-testid="schedule-name" maxLength={80} autoComplete="off" value={name} readOnly={busy} onChange={(event) => { setNamed(true); setName(event.target.value); }} /></label>

          <div className="schedule-when">
            <div className="segments" role="radiogroup" aria-label="What starts it">
              {KINDS.map(([kind, title]) => (
                <label key={kind}><input type="radio" name="schedule-kind" data-testid={`schedule-${kind}`} checked={when.kind === kind} disabled={busy} onChange={() => change({ when: old?.when.kind === kind ? old.when : startOf(kind) })} />{title}</label>
              ))}
            </div>
            {when.kind === "days" ? (
              <>
                <div className="schedule-days" role="group" aria-label="Days">
                  {DAYS.map((day, i) => (
                    <button key={day} type="button" className="secondary" data-testid="schedule-day" aria-pressed={when.days.includes(i)} aria-label={day} title={day} disabled={busy} onClick={() => change({ when: { ...when, days: when.days.includes(i) ? when.days.filter((one) => one !== i) : [...when.days, i].sort() } })}>{day.slice(0, 2)}</button>
                  ))}
                </div>
                <input type="time" className="value-field" data-testid="schedule-time" aria-label="Time" value={when.at} disabled={busy} required onChange={(event) => change({ when: { ...when, at: event.target.value } })} />
              </>
            ) : when.kind === "hours" && (
              <>
                <Choice testId="schedule-every" label="Every" disabled={busy} value={when.every} text={when.every === 1 ? "Every hour" : `Every ${when.every} hours`} options={EVERY.map((n) => ({ value: n as number, name: n === 1 ? "Every hour" : `Every ${n} hours` }))} pick={(every) => change({ when: { ...when, every } })} />
                <Choice testId="schedule-minute" label="Minute" disabled={busy} value={when.minute} text={`At :${two(when.minute)}`} options={[...new Set([0, 15, 30, 45, when.minute])].sort((a, b) => a - b).map((n) => ({ value: n, name: `At :${two(n)}` }))} pick={(minute) => change({ when: { ...when, minute } })} />
              </>
            )}
          </div>
          {isEvent(when) ? (
            <>
              {when.kind === "news" ? <NewsFields when={when} server={server} setup={setup} disabled={busy} set={(when) => change({ when })} /> : <RequestNote server={server} />}
              <AskNote />
            </>
          ) : (
            <>
              <p className="form-note" data-testid="schedule-times" role="status">
                {noTimes ? shown(noTimes) : next && next.length > 0 ? `Next: ${next.map((one) => momentWords(one, Date.now())).join(", ")}.` : key === undefined ? "Choose a server to see the next times." : next ? "This never happens." : "Looking"}
                {part.zone !== HERE && ` It goes by the clock in ${shown(part.zone)}.`} {server ? serverName(server) : "The server"} has to be on. A computer that sleeps misses the time.
              </p>
              <Field name="After missed times">
                <div className="segments" role="radiogroup" aria-label="After missed times">
                  {(["skip", "once"] as const).map((missed) => <label key={missed}><input type="radio" name="schedule-missed" data-testid={`schedule-missed-${missed}`} checked={part.missed === missed} disabled={busy} onChange={() => change({ missed })} />{missed === "skip" ? "Wait for the next time" : "Run once when it is back"}</label>)}
                </div>
              </Field>
              <fieldset className="schedule-commands" disabled={busy}>
                <legend>Commands without asking</legend>
                {part.commands.map((one, i) => <CommandRow key={i} one={one} secrets={secrets ?? []} set={(next) => change({ commands: next ? part.commands.map((old, n) => (n === i ? next : old)) : part.commands.filter((_, n) => n !== i) })} />)}
                <button type="button" className="quiet-button with-icon" data-testid="schedule-add-command" onClick={() => change({ commands: [...part.commands, { command: "", names: [] }] })}><Icon name="plus" size={14} />Add a command</button>
                <p className="form-note">Exactly these words. Everything else that the agent would ask ends the run as <b>Needs you</b>. It never waits, and nothing says yes for you. An agent that can change files can make a command do anything, also with its secrets.</p>
              </fieldset>
            </>
          )}

          <fieldset className="schedule-limits-form" disabled={busy}>
            <legend>Limits</legend>
            <Limit testId="schedule-minutes" name="Minutes for one run" value={part.minutes} most={LIMITS.minutes} set={(minutes) => change({ minutes })} />
            <Limit testId="schedule-day-runs" name="Runs in a day" value={part.dayRuns} most={LIMITS.dayRuns} set={(dayRuns) => change({ dayRuns })} />
            <Limit testId="schedule-day-minutes" name="Minutes in a day" value={part.dayMinutes} most={LIMITS.dayMinutes} set={(dayMinutes) => change({ dayMinutes })} />
            <Field name="Ends">
              <Choice
                testId="schedule-ends" label="Ends" disabled={busy} value={endsIn} text={endWords(part.ends)} options={ENDS.map(([name, value]) => ({ value: value as number | null, name }))}
                pick={(days) => { setEndsIn(days); change({ ends: days === null ? null : Date.now() + days * DAY }); }}
              />
            </Field>
          </fieldset>
          <p className="form-note">ADE doesn't know how much of your plan the agent has left. After 3 runs in a row that failed{isEvent(when) ? "" : " or needed you"}, the schedule pauses.{old?.working && " The run that works now keeps what it began with."}</p>
          <p className="dialog-error" role="alert" data-testid="schedule-form-problem">{shown(problem)}</p>
          <div className="dialog-actions">
            {old && <button type="button" className={`secondary apart${step === "sure" ? " error" : ""}`} data-testid="schedule-remove" disabled={busy} onClick={remove}>{step === "deleting" ? "Deleting" : step === "sure" ? `Delete it and its history${old.working ? ", and stop its run" : ""}` : "Delete"}</button>}
            <button type="button" className="refuse" disabled={busy} onClick={close}>Cancel</button>
            <button type="submit" className="primary" data-testid="schedule-save" disabled={busy || !setup || key === undefined || name.trim() === "" || gaps.length > 0 || !isWhole(when)}>{step === "saving" ? "Saving" : "Save"}</button>
          </div>
        </form>
      )}
    </Dialog>
  );
}

function CommandRow({ one: { command, names }, secrets, set }: { one: Allowed; secrets: string[]; set: (next: Allowed | null) => void }) {
  const all = [...new Set([...names, ...secrets])].sort();
  const plainWords = shown(command);
  return (
    <div className="schedule-command-row">
      <input type="text" className="value-field" data-testid="schedule-command" aria-label="Command" placeholder="pnpm test" spellCheck={false} autoComplete="off" maxLength={4_000} value={command} onChange={(event) => set({ command: event.target.value, names })} />
      {all.length > 0 && (
        <Menu testId="schedule-secrets" className="value-field choice-field schedule-choice" button={<><Icon name="key" size={14} /><span className="cut">{names.length === 0 ? "No secrets" : names.length === 1 ? shown(names[0]!) : many(names.length, "secret")}</span></>}>
          {() => (
            <div role="menu" aria-label="Secrets that it gets" className="menu-items">
              {all.map((name) => (
                <button key={name} type="button" role="menuitemcheckbox" aria-checked={names.includes(name)} data-testid="schedule-secret" data-name={name} onClick={() => set({ command, names: names.includes(name) ? names.filter((one) => one !== name) : [...names, name].sort() })}>
                  <span className="code-order">{shown(name)}</span>{names.includes(name) && <Icon name="check" />}
                </button>
              ))}
            </div>
          )}
        </Menu>
      )}
      <button type="button" className="icon-button" data-testid="schedule-drop-command" aria-label="Remove this command" title="Remove this command" onClick={() => set(null)}><Icon name="close" size={14} /></button>
      {plainWords !== command && <p className="form-note warning">It has hidden characters: <code>{plainWords}</code></p>}
    </div>
  );
}

function Limit({ testId, name, value, most, set }: { testId: string; name: string; value: number; most: number; set: (value: number) => void }) {
  return <label>{name}<input type="number" className="value-field" data-testid={testId} min={1} max={most} required value={Number.isNaN(value) ? "" : value} onChange={(event) => set(event.target.valueAsNumber)} /></label>;
}
