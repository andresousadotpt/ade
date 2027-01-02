import { serverOf, type Session } from "@ade/client";
import { memo, useSyncExternalStore } from "react";
import { AgentIcon, useAgent } from "./agent-icon.tsx";
import { getNow, subscribeNow } from "./clock.ts";
import { agentName, client, useServer } from "./core.ts";
import { showHidden } from "./hidden-characters.ts";
import { Icon } from "./icons.tsx";
import { colourOf, subscribeColours } from "./project-colours.ts";
import { badge, counts, isSnoozed, needsUser, statusOf } from "./session-list.ts";
import { awayStatus, serverName } from "./server-words.ts";
import { modelNames, type Group } from "./several.ts";

/** An icon and words, so that colour is never the only sign. Only this is drawn again when a minute is over. */
export const Status = memo(function Status({ session }: { session: Session }) {
  const server = useServer(session.id);
  // While its server is away, nobody knows if it still runs or waits.
  const away = session.settled || isSnoozed(session) || session.status === "done" ? undefined : awayStatus(server, 0);
  const words = useSyncExternalStore(subscribeNow, () => (away === undefined ? statusOf(session, getNow()).words : awayStatus(server, getNow())!));
  if (away !== undefined) {
    const isBack = server?.state === "reconnecting";
    return <span className={`status with-icon ${isBack ? "needs_you" : "away"}`}><Icon name={isBack ? "sync" : "alert"} size={14} />{words}</span>;
  }
  return <span className={`status with-icon ${isSnoozed(session) ? "limited" : needsUser(session) ? "needs_you" : session.limit && session.status === "done" ? "limited" : session.status}`}><Icon name={statusOf(session, 0).icon} size={14} />{words}</span>;
}, (a, b) => same(a.session, b.session));

/** Drawn again when the user gives the project another colour. */
export function useBadge(project: string): ReturnType<typeof badge> {
  useSyncExternalStore(subscribeColours, () => colourOf(project));
  return badge(project);
}

/** One session in the list of the desktop or the phone. */
export const SessionRow = memo(function SessionRow({ session, open, pick, helpers = 0 }: { session: Session; open: boolean; pick: (id: string) => void; /** How many agents work for it now. */ helpers?: number }) {
  const server = useServer(session.id);
  const agent = useAgent(session.agent, session.id);
  const { letters, colour } = useBadge(session.project);
  const { changes } = session;
  return (
    <button type="button" className={`session ${session.settled || isSnoozed(session) ? "settled" : needsUser(session) ? "needs_you" : session.status}`} data-testid={`session-${session.id}`} aria-current={open || undefined} onClick={() => pick(session.id)}>
      <span className="session-line">
        <span className={`badge colour-${colour}`} aria-hidden>{letters}</span>
        <span className="project">{showHidden(session.project).text}</span>
        <Status session={session} />
      </span>
      <span className="title">{showHidden(session.title).text}</span>
      <span className="session-line">
        <Icon name={server?.key ? "server" : "laptop"} size={14} />
        <span className="computer">{serverName(server)}{server?.state === "offline" && ", offline"}</span>
        {session.schedule && <span className="counts with-icon" data-testid="of-schedule" role="img" aria-label="A schedule started it" title={`The schedule ${showHidden(session.schedule.name).text} started it`}><Icon name="clock" size={14} /></span>}
        {helpers > 0 && <span className="counts with-icon" data-testid="helper-count" role="img" aria-label={helpers === 1 ? "1 helper works" : `${helpers} helpers work`} title={helpers === 1 ? "1 helper works" : `${helpers} helpers work`}><Icon name="bot" size={14} />{helpers}</span>}
        {changes && counts(changes) !== "" && <span className="counts">{counts(changes)}</span>}
        <AgentIcon name={agent?.name ?? session.agent} icon={agent?.icon} />
      </span>
    </button>
  );
}, (a, b) => a.open === b.open && a.helpers === b.helpers && same(a.session, b.session));

/** The name of a model, as the list and the page say it. */
export const useModelNames = (members: readonly Session[]): string[] => {
  const all = useSyncExternalStore(client.subscribeAgents, () => JSON.stringify(modelNames(members, ({ agent, id }) => agentName(agent, serverOf(id)))));
  return (JSON.parse(all) as string[]).map((name) => showHidden(name).text);
};

const tone = (session: Session): string => (session.settled ? "settled" : isSnoozed(session) ? "snoozed" : needsUser(session) ? "needs_you" : session.status);

/** One task that several models got: one entry, with a line for each model. */
export function SeveralRow({ group: { id, title, first, members }, open, openId, pick, compare }: { group: Group; open: boolean; openId: string | undefined; pick: (id: string) => void; compare: (group: string) => void }) {
  const { letters, colour } = useBadge(first.project);
  const names = useModelNames(members);
  return (
    <div className="session several" data-testid="several" data-value={id} data-open={open || undefined}>
      <button type="button" className="several-task" aria-current={open || undefined} aria-label={`Compare ${members.length} models: ${showHidden(title).text}`} onClick={() => compare(id)}>
        <span className="session-line">
          <span className={`badge colour-${colour}`} aria-hidden>{letters}</span>
          <span className="project">{showHidden(first.project).text}</span>
          <Status session={first} />
        </span>
        <span className="title">{showHidden(title).text}</span>
      </button>
      {members.map((member, i) => <SeveralLine key={member.id} session={member} name={names[i]!} open={member.id === openId} pick={pick} />)}
    </div>
  );
}

function SeveralLine({ session, name, open, pick }: { session: Session; name: string; open: boolean; pick: (id: string) => void }) {
  const agent = useAgent(session.agent, session.id);
  const { words, icon } = statusOf(session, 0);
  return (
    <button type="button" className={`several-one ${tone(session)}`} data-testid="several-one" data-value={session.id} aria-current={open || undefined} onClick={() => pick(session.id)}>
      <AgentIcon name={agent?.name ?? session.agent} icon={agent?.icon} />
      <span className="cut">{name}</span>
      {session.changes && counts(session.changes) !== "" && <span className="counts">{counts(session.changes)}</span>}
      <span className="several-sign" role="img" aria-label={words} title={words}><Icon name={icon} size={14} /></span>
    </button>
  );
}

/** The number of rows changes up to four times a second and is not shown. */
const same = (a: Session, b: Session) =>
  a.id === b.id && a.title === b.title && a.project === b.project && a.agent === b.agent && a.settled === b.settled
  && a.status === b.status && a.statusAt === b.statusAt && a.waiting === b.waiting && a.schedule?.waits === b.schedule?.waits
  && a.snoozed?.until === b.snoozed?.until && a.limit?.until === b.limit?.until && a.limit?.waits === b.limit?.waits
  && a.changes?.added === b.changes?.added && a.changes?.removed === b.changes?.removed;
