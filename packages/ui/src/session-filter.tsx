import type { Session } from "@ade/client";
import { agentName, useServers } from "./core.ts";
import { showHidden } from "./hidden-characters.ts";
import { Icon } from "./icons.tsx";
import { Menu } from "./menu.tsx";
import { serverName } from "./server-words.ts";
import { STATES, type Filter, type Groups } from "./session-list.ts";

const words = (text: string) => showHidden(text).text;
/** Of each kind. Other servers choose these names. */
const MOST = 50;
const sorted = (names: Iterable<string>) => [...new Set(names)].sort((a, b) => a.localeCompare(b));
export const isFiltered = (filter: Filter): boolean => Object.values(filter).some((value) => value !== undefined);

/** The button that limits the list of sessions. A choice that is chosen already goes away with another click. */
export function FilterMenu({ sessions, filter, change }: { sessions: Session[]; filter: Filter; change: (filter: Filter) => void }) {
  const servers = useServers();
  const kinds: FilterKind<keyof Filter>[] = [
    ...(servers.length > 1 ? [{ kind: "server" as const, title: "Server", choices: servers.map((server): [string, string] => [server.key, serverName(server)]) }] : []),
    { kind: "state", title: "State", choices: Object.entries(STATES) },
    { kind: "agent", title: "Agent", choices: sorted(sessions.map(({ agent }) => agent)).map((agent) => [agent, words(agentName(agent))]) },
    { kind: "project", title: "Project", choices: sorted(sessions.map(({ project }) => project)).map((project) => [project, words(project)]) },
  ];
  return <Filters kinds={kinds} filter={filter} change={change} />;
}

export type FilterKind<K> = { kind: K; title: string; choices: [value: string, name: string][] };

export function Filters<F extends Record<string, string | undefined>>({ kinds, filter, change }: { kinds: FilterKind<keyof F & string>[]; filter: F; change: (filter: F) => void }) {
  return (
    <Menu button={<Icon name="filter" />} label="Filter" testId="filter" className={Object.values(filter).some((value) => value !== undefined) ? "icon-button on" : "icon-button"}>
      {(close) => (
        <div role="menu" aria-label="Filter" className="menu-items">
          {kinds.map(({ kind, title, choices }) => (
            <div key={kind} role="group" aria-label={title}>
              <p className="menu-title" aria-hidden>{title}</p>
              {choices.slice(0, MOST).map(([value, name]) => {
                const on = filter[kind] === value;
                return (
                  <button key={value} type="button" role="menuitemcheckbox" aria-checked={on} data-testid="filter-choice" data-kind={kind} data-value={value} onClick={() => { change({ ...filter, [kind]: on ? undefined : value }); close(); }}>
                    <span>{name}</span>{on && <Icon name="check" />}
                  </button>
                );
              })}
              {choices.length > MOST && <p className="menu-title">{choices.length - MOST} more. Search for them</p>}
            </div>
          ))}
        </div>
      )}
    </Menu>
  );
}

/** What the list is limited to. */
export function FilterLine({ filter: { server, state, agent, project }, clear }: { filter: Filter; clear: () => void }) {
  const on = useServers().find(({ key }) => key === server);
  const chosen = [on && serverName(on), state && STATES[state as keyof Groups], agent && words(agentName(agent)), project && words(project)].filter(Boolean);
  return <OnlyLine words={chosen.join(", ")} all="Show all sessions" clear={clear} />;
}

export function OnlyLine({ words, all, clear }: { words: string; all: string; clear: () => void }) {
  return (
    <p className="filter-line">
      <span className="cut">Only {words}</span>
      <button type="button" className="icon-button" data-testid="filter-clear" aria-label={all} title={all} onClick={clear}><Icon name="close" size={14} /></button>
    </p>
  );
}
