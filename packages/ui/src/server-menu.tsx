import { serverOf, type Server } from "@ade/client";
import { useSyncExternalStore } from "react";
import { getNow, subscribeNow } from "./clock.ts";
import { client } from "./core.ts";
import { Icon } from "./icons.tsx";
import { Menu } from "./menu.tsx";
import { useLooks } from "./server-looks.ts";
import { menuWords, serverName, STATES } from "./server-words.ts";
import { whereText } from "./tool-words.ts";

type Props = {
  testId?: string;
  servers: Server[];
  chosen: Server;
  disabled: boolean;
  pick: (key: string) => void;
  /** The button says "Runs on hetzner-1", and not only the name. */
  runs?: boolean;
  /** The button says "On hetzner-1". */
  on?: boolean;
  /** Something about a server that counts more than how full it is. */
  note?: (server: Server) => string | undefined;
  /** Opens the dialog that adds a server. */
  add?: () => void;
};

/** The server that something runs on, from the mockup 06. */
export function ServerMenu({ testId = "new-session-server", servers, chosen, disabled, pick, runs = false, on = false, note, add }: Props) {
  return (
    <Menu testId={testId} className="pill strong" disabled={disabled} button={<><Icon name={chosen.key === "" ? "laptop" : "server"} /><span className="cut">{runs || on ? `${runs ? "Runs on" : "On"} ${whereText(chosen)}` : serverName(chosen)}</span></>}>
      {(close) => (
        <div role="menu" aria-label="Server" className="menu-items server-choices">
          <Choices servers={servers} chosen={chosen} note={note} pick={(key) => { pick(key); close(); }} />
          {add && <button type="button" role="menuitem" className="apart" data-testid="server-choice-add" onClick={() => { close(); add(); }}><Icon name="plus" /><span>Add server</span></button>}
        </div>
      )}
    </Menu>
  );
}

/** Only an open menu asks the servers how they are. */
function Choices({ servers, chosen, note, pick }: { servers: Server[]; chosen: Server; note: Props["note"]; pick: (key: string) => void }) {
  const looks = useLooks(servers);
  const now = useSyncExternalStore(subscribeNow, getNow);
  const sessions = useSyncExternalStore(client.subscribeSessions, client.sessions);
  return servers.map((server) => {
    const { words, tone } = STATES[server.state];
    return (
      <button key={server.key} type="button" role="menuitemradio" aria-checked={server === chosen} data-testid="server-choice" data-value={server.name} data-state={server.state} onClick={() => pick(server.key)}>
        <Icon name={server.key === "" ? "laptop" : "server"} />
        <span>{serverName(server)}<small>{note?.(server) ?? menuWords(server, sessions.filter(({ id }) => serverOf(id) === server.key), looks.get(server.key)?.about, now)}</small></span>
        <span className={`status ${tone}`}><span>{words}</span></span>
      </button>
    );
  });
}
