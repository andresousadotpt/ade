import type { Processes, ProjectFolder, Server, Session } from "@ade/client";
import { useEffect, useState } from "react";
import { newSessionOn, openCommands, openMarket } from "./app.ts";
import { CopyButton } from "./copy-button.tsx";
import { client } from "./core.ts";
import { Icon } from "./icons.tsx";
import { RowView, shown, words } from "./page.tsx";
import { forwardCommand, serverName } from "./server-words.ts";
import { ToolLogo } from "./tool-logo.tsx";
import { placeText, toolAppState } from "./tool-words.ts";
import { useToolApps } from "./use-tool-apps.ts";

// The tabs of the page of a server that only it can fill: its projects, its apps and its ports. From the mockup 08.

export const TABS = [["overview", "Overview"], ["projects", "Projects"], ["apps", "Apps"], ["ports", "Ports"], ["settings", "Settings"]] as const;
export type ServerTab = (typeof TABS)[number][0];

/** Nobody else knows them. */
const Away = ({ server }: { server: Server }) => <p className="settings-note">They can be seen when {serverName(server)} is connected.</p>;

export function Projects({ server, sessions }: { server: Server; /** Its own. */ sessions: Session[] }) {
  const [projects, setProjects] = useState<ProjectFolder[]>();
  const [problem, setProblem] = useState("");
  const ready = server.state === "ready";
  const names = [...new Set(sessions.map(({ project }) => project))].sort().join("\n");
  useEffect(() => {
    if (!ready) return;
    let on = true;
    client.at(server.key).projects().then((next) => {
      if (!on) return;
      setProjects(next);
      setProblem("");
    }, (error: unknown) => on && setProblem(words(error)));
    return () => {
      on = false;
    };
  }, [server.key, ready, names]);
  if (!projects) return ready ? <p className={problem ? "form-note error" : "settings-note"} role={problem ? "alert" : "status"}>{problem || "Asking for them"}</p> : <Away server={server} />;
  const countOf = (name: string) => sessions.filter(({ project, settled }) => project === name && !settled).length;
  return (
    <section>
      {projects.length > 0 && (
        <ul className="settings-rows">
          {projects.map(({ path, name }) => {
            const count = countOf(name);
            return (
              <RowView key={path} row={{
                id: path, testId: "server-project", dataName: name, name, about: path, icon: <Icon name="project" />,
                ...(count > 0 ? { state: { words: count === 1 ? "1 open session" : `${count} open sessions`, tone: "info" } } : {}),
                control: (
                  <>
                    <button type="button" className="secondary" data-testid="project-commands" disabled={!ready} aria-label={`Commands of ${shown(name)}`} onClick={() => openCommands({ server: server.key, of: { folder: path } })}>Commands</button>
                    <button type="button" className="secondary" data-testid="project-session" disabled={!ready} aria-label={`New session in ${shown(name)}`} onClick={() => newSessionOn(server.key, path)}>New session</button>
                  </>
                ),
              }} />
            );
          })}
        </ul>
      )}
      <p className="settings-note">{projects.length === 0 ? "No agent has worked in a folder there yet. A new session asks for one." : "The folders where agents worked, the last used first."}</p>
    </section>
  );
}

export function ConnectedApps({ server }: { server: Server }) {
  const { all, problems } = useToolApps([server]);
  const apps = all[0]?.apps;
  const name = serverName(server);
  const find = <button type="button" className="secondary" data-testid="server-find-apps" onClick={() => openMarket("apps", server.key)}>Find apps</button>;
  if (!apps) return problems[0] ? <p className="form-note error" role="alert">{problems[0].words}</p> : server.state === "ready" ? <p className="settings-note" role="status">Asking for them</p> : <Away server={server} />;
  return (
    <section>
      {apps.length > 0 && (
        <ul className="settings-rows">
          {apps.map((app) => (
            <RowView key={app.id} row={{
              id: app.id, testId: "server-tool", dataName: app.name, name: app.name, about: placeText(app.place), state: toolAppState(app),
              icon: <ToolLogo server={server.key} account={app.accounts[0]?.id ?? ""} name={app.name} />,
              control: <button type="button" className="secondary" aria-label={`Open ${shown(app.name)}`} onClick={() => openMarket({ server: server.key, app: app.id })}>Open</button>,
            }} />
          ))}
        </ul>
      )}
      <div className="server-box">
        <p>{apps.length === 0 ? `No app is connected on ${name}. Agents there have only their own tools.` : `Agents on ${name} can use these, as far as their rules allow it. Each server has its own.`}</p>
        {find}
      </div>
    </section>
  );
}

export function Ports({ server, processes, problem, sessions }: { server: Server; processes: Processes | undefined; problem: string; /** Its own. */ sessions: Session[] }) {
  const name = serverName(server);
  const home = server.key === "";
  if (!processes) return server.state !== "ready" ? <Away server={server} /> : problem ? <p className="settings-note" role="alert" data-testid="ports-problem">{name} can't say it. Its ADE may be older than this app. {problem}</p> : <p className="settings-note" role="status">Asking for them</p>;
  const { more } = processes;
  // What an agent started is what somebody looks for, and ADE itself is not.
  const ports = [...processes.ports].sort((a, b) => Number(a.own) - Number(b.own) || Number(a.session === null) - Number(b.session === null) || a.port - b.port);
  const titleOf = (id: string) => sessions.find((session) => session.id === id)?.title ?? "a session that is gone";
  const isOpen = ports.some(({ open, own }) => open && !own);
  return (
    <section>
      {ports.length > 0 && (
        <ul className="settings-rows" data-testid="server-ports">
          {ports.map(({ port, open, program, session, own }, i) => {
            const command = home ? undefined : forwardCommand(server, port);
            return <RowView key={i} row={{
              id: String(port), testId: "server-port", dataName: String(port), name: String(port), icon: <Icon name={own ? "server" : "terminal"} />,
              about: own ? "ADE's server" : `${program || "A program that nobody can look into"}${session === null ? "" : `, started in ${titleOf(session)}`}`,
              state: open ? { words: "Open to other computers", tone: "needs_you" } : { words: `Only on ${home ? "this computer" : name}`, tone: "info" },
              control: !own && (home || command !== undefined) && <CopyButton text={home ? `http://127.0.0.1:${port}` : command!} label={home ? `Copy the address of port ${port}` : `Copy the command for port ${port}`} testId="port-copy">{home ? "Copy address" : "Copy command"}</CopyButton>,
            }} />;
          })}
        </ul>
      )}
      <p className="settings-note">
        {ports.length === 0 ? `No program of your user listens on ${name}. ` : ""}{more ? "There are more. " : ""}ADE sees only the programs of your user there.
        {isOpen && " A firewall or your network can still stop other computers."}
        {ports.some(({ own }) => !own) && !home && forwardCommand(server, 1) !== undefined && " The copied command opens the port on this computer, over SSH, for as long as it runs."}
      </p>
    </section>
  );
}
