import type { Session } from "@ade/client";
import { memo, useSyncExternalStore } from "react";
import { AgentIcon, useAgent } from "./agent-icon.tsx";
import { getNow, subscribeNow } from "./clock.ts";
import { useServer } from "./core.ts";
import { showHidden } from "./hidden-characters.ts";
import { Icon } from "./icons.tsx";
import { badge, counts, statusOf } from "./session-list.ts";
import { awayStatus, serverName } from "./server-words.ts";

/** An icon and words, so that colour is never the only sign. Only this is drawn again when a minute is over. */
export const Status = memo(function Status({ session }: { session: Session }) {
  const server = useServer(session.id);
  // While its server is away, nobody knows if it still runs or waits.
  const away = session.settled || session.status === "done" ? undefined : awayStatus(server, 0);
  const words = useSyncExternalStore(subscribeNow, () => (away === undefined ? statusOf(session, getNow()).words : awayStatus(server, getNow())!));
  if (away !== undefined) return <span className="status with-icon away"><Icon name="away" size={14} />{words}</span>;
  return <span className={`status with-icon ${session.status}`}><Icon name={statusOf(session, 0).icon} size={14} />{words}</span>;
}, (a, b) => same(a.session, b.session));

/** One session in the list of the desktop or the phone. */
export const SessionRow = memo(function SessionRow({ session, open, pick }: { session: Session; open: boolean; pick: (id: string) => void }) {
  const server = useServer(session.id);
  const agent = useAgent(session.agent, session.id);
  const { letters, colour } = badge(session.project);
  const { changes } = session;
  return (
    <button type="button" className={`session ${session.settled ? "settled" : session.status}`} data-testid={`session-${session.id}`} aria-current={open || undefined} onClick={() => pick(session.id)}>
      <span className="session-line">
        <span className={`badge colour-${colour}`} aria-hidden>{letters}</span>
        <span className="project">{showHidden(session.project).text}</span>
        <Status session={session} />
      </span>
      <span className="title">{session.title}</span>
      <span className="session-line">
        <Icon name={server?.key ? "server" : "laptop"} size={14} />
        <span className="computer">{serverName(server)}</span>
        {changes && counts(changes) !== "" && <span className="counts">{counts(changes)}</span>}
        <AgentIcon name={agent?.name ?? session.agent} icon={agent?.icon} />
      </span>
    </button>
  );
}, (a, b) => a.open === b.open && same(a.session, b.session));

/** The number of rows changes up to four times a second and is not shown. */
const same = (a: Session, b: Session) =>
  a.id === b.id && a.title === b.title && a.project === b.project && a.agent === b.agent && a.settled === b.settled
  && a.status === b.status && a.statusAt === b.statusAt && a.waiting === b.waiting
  && a.changes?.added === b.changes?.added && a.changes?.removed === b.changes?.removed;
