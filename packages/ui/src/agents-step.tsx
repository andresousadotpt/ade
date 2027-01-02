import type { Server } from "@ade/client";
import { closeServers, computer, newSessionOn } from "./app.ts";
import { client, useAgentsVersion } from "./core.ts";
import { Dialog } from "./dialog.tsx";
import { Icon } from "./icons.tsx";
import { FindAgents, ServerAgents } from "./server-agents.tsx";
import { awayWords, serverName } from "./server-words.ts";

/** The last step of adding a server: its agents. From the mockup 09. */
export function AgentsStep({ server, close }: { server: Server; close: () => void }) {
  useAgentsVersion();
  const name = serverName(server);
  const agents = client.server(server.key)?.agents();
  const none = agents?.length === 0;
  const start = () => {
    close();
    closeServers();
    newSessionOn(server.key);
  };
  return (
    <Dialog name="server-agents" title={server.state === "ready" ? `${name} is ready` : awayWords(server)} about={`Sign in to agents there, separately from ${computer.replace(/^This computer$/, "this computer")}`} close={close}>
      <ServerAgents server={server} big testId="ready-agent" none={<p>It has no agents yet.</p>} />
      <div className="dialog-actions">
        <FindAgents leave={close} server={server.key} quiet />
        <button type="button" className="secondary" data-testid="ready-done" onClick={close}>Done</button>
        <button type="button" className="primary with-icon" data-testid="ready-session" disabled={server.state !== "ready" || !agents || none} onClick={start}><Icon name="plus" />New session here</button>
      </div>
    </Dialog>
  );
}
