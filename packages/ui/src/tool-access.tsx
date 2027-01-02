import type { Server, ToolAccount, ToolApp, ToolApps } from "@ade/client";
import { useRef, useState, useSyncExternalStore, type ReactNode } from "react";
import { client } from "./core.ts";
import { Dialog } from "./dialog.tsx";
import { shown } from "./page.tsx";
import { ALL, accessOf, toolAccountName } from "./tool-words.ts";
import { Problem, useWork } from "./tool-work.tsx";
import { projectNames } from "./variables.ts";

// Who may use an account of a connected app: the agents, and the projects that they work in. From the mockup 03.

/** What one form can change. */
export type Part = "name" | "projects" | "agents";
/** The names of the agents of one server, by their ids. */
export function useAgentNames(server: string): ReadonlyMap<string, string> {
  const agents = useSyncExternalStore(client.subscribeAgents, () => client.at(server).agents());
  return new Map((agents ?? []).map(({ id, name }) => [id, shown(name)]));
}
const isSame = (a: readonly string[], b: readonly string[]) => a.length === b.length && a.every((one) => b.includes(one));

type OfForm = { server: Server; app: ToolApp; account: ToolAccount; projects: ToolApps["projects"]; parts: Part[]; button: string; saved: () => void; children?: ReactNode };
export function AccountForm({ server, app, account, projects, parts, button, saved, children }: OfForm) {
  const called = useRef<HTMLInputElement>(null);
  const [inProjects, setInProjects] = useState<string[] | null>(account.projects.includes(ALL) ? null : account.projects);
  const [forAgents, setForAgents] = useState<string[] | null>(account.agents ?? null);
  const agents = useAgentNames(server.key);
  const work = useWork();
  /** As it was when this opened. What the user didn't touch stays as it is now, and that can be something else. */
  const [before] = useState({ projects: account.projects, agents: account.agents ?? null });
  const save = async () => {
    const at = client.at(server.key);
    if (called.current) {
      const name = called.current.value.trim();
      if (name !== (account.name ?? "")) await at.nameToolAccount(account.id, name);
    }
    const next = inProjects ?? [ALL];
    const projects = parts.includes("projects") && !isSame(next, before.projects) ? next : undefined;
    const others = forAgents === null ? before.agents !== null : before.agents === null || !isSame(forAgents, before.agents);
    // Both at once: between two changes, more could be open than the user wants.
    if (parts.includes("agents") && others) await at.giveToolTo(account.id, forAgents, projects);
    else if (projects) await at.giveTool(account.id, projects);
  };
  return (
    <form className="variable-form" onSubmit={(event) => { event.preventDefault(); if (!work.busy) work.run(save(), saved); }}>
      {parts.includes("name") && <label>Name for this account, if you like<input ref={called} type="text" className="value-field" data-testid="tool-account-name" defaultValue={account.name ?? ""} maxLength={60} autoComplete="off" spellCheck={false} placeholder={`Work, for example. Otherwise “${toolAccountName({ ...account, name: null }, app.place)}”`} /></label>}
      {parts.includes("projects") && <Choice what="project" title="Agents in these projects can use it" known={projectNames(projects)} chosen={inProjects} choose={setInProjects} none="There is no project on this server yet. Choose it here after your first session." />}
      {parts.includes("agents") && <Choice what="agent" title="These agents can use it" known={agents} chosen={forAgents} choose={setForAgents} none="This server has no agent yet." />}
      {(parts.includes("projects") || parts.includes("agents")) && <p className="form-note">An agent gets a new app when it starts the next time. Taking one away counts at once.</p>}
      <Problem of={work.problem} />
      <div className="dialog-actions">{children}<button type="submit" className="primary" data-testid="tool-save" disabled={work.busy}>{work.busy ? "Saving" : button}</button></div>
    </form>
  );
}

type OfChoice = { what: "project" | "agent"; title: string; /** Their names by their ids. */ known: ReadonlyMap<string, string>; /** Null is all of them. */ chosen: string[] | null; choose: (chosen: string[] | null) => void; none: string };
function Choice({ what, title, known, chosen, choose, none }: OfChoice) {
  /** What was ticked before "All". */
  const last = useRef(chosen ?? []);
  const all = [...known.keys(), ...(chosen ?? []).filter((id) => !known.has(id))];
  const turn = (id: string) => {
    last.current = chosen!.includes(id) ? chosen!.filter((one) => one !== id) : [...chosen!, id];
    choose(last.current);
  };
  return (
    <fieldset className="tool-projects">
      <legend>{title}</legend>
      <div className="segments" role="radiogroup" aria-label={what === "project" ? "Projects" : "Agents"}>
        <label><input type="radio" name={`tool-${what}s`} data-testid={`tool-${what}s-some`} checked={chosen !== null} onChange={() => choose(last.current)} />Only some</label>
        <label><input type="radio" name={`tool-${what}s`} data-testid={`tool-${what}s-all`} checked={chosen === null} onChange={() => choose(null)} />All, also new ones</label>
      </div>
      {chosen !== null && (all.length === 0 ? <p className="form-note">{none}</p> : (
        <ul className="import-rows server-ticks">
          {all.map((id) => (
            <li key={id} data-testid={`tool-${what}`} data-name={known.get(id)}><label><input type="checkbox" checked={chosen.includes(id)} onChange={() => turn(id)} /><span className="code-order">{known.get(id) ?? `${what === "project" ? "A project" : "An agent"} that is gone`}</span></label></li>
          ))}
        </ul>
      ))}
    </fieldset>
  );
}

export function AccessDialog({ server, app, account, projects, parts, picture, close, finish }: { server: Server; app: ToolApp; account: ToolAccount; projects: ToolApps["projects"]; parts: Part[]; picture: ReactNode; close: () => void; finish: (said: string) => void }) {
  return (
    <Dialog name="tool-access" title={`Who can use ${shown(app.name)}`} about={shown(toolAccountName(account, app.place))} picture={picture} close={close}>
      <AccountForm server={server} app={app} account={account} projects={projects} parts={parts} button="Save" saved={() => finish("Saved.")}>
        <button type="button" className="refuse" onClick={close}>Cancel</button>
      </AccountForm>
    </Dialog>
  );
}

/** The rows of "Available to". One account has a row for the projects and one for the agents, and several have one row each. */
export function accessRows(app: ToolApp, projects: ReadonlyMap<string, string>, agents: ReadonlyMap<string, string>): { id: string; account: ToolAccount; name: string; about: string; parts: Part[]; icon: "project" | "bot" | "person" }[] {
  const only = app.accounts.length === 1 ? app.accounts[0]! : undefined;
  if (!only) {
    return app.accounts.map((account) => {
      const { project, agent } = accessOf(account, projects, agents);
      return { id: account.id, account, name: toolAccountName(account, app.place), about: [account.projects.includes(ALL) || account.projects.length === 0 ? project.name : project.about, agent && (agent.few ? agent.about : agent.name)].filter(Boolean).join(". "), parts: agent ? ["projects", "agents"] : ["projects"], icon: "person" };
    });
  }
  const { project, agent } = accessOf(only, projects, agents);
  return [
    { id: "projects", account: only, ...project, parts: ["projects"], icon: "project" },
    ...(agent ? [{ id: "agents", account: only, name: agent.name, about: agent.about, parts: ["agents"] as Part[], icon: "bot" as const }] : []),
  ];
}
