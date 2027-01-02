import type { ProjectCommand } from "@ade/client";
import { serverOf } from "@ade/client";
import { useSyncExternalStore } from "react";
import { getScreen, isFull, openCommands, runCommand, subscribeScreen } from "./app.ts";
import { Icon } from "./icons.tsx";
import { Menu } from "./menu.tsx";
import { shown } from "./page.tsx";
import { useCommands } from "./use-commands.ts";

export const openOf = (session: string) => openCommands({ server: serverOf(session), of: { session } });
export const click = (session: string, { id, allowed }: ProjectCommand) => (allowed ? runCommand(session, id) : openOf(session));

/** The buttons of the project, in the header of a chat. It asks for them when it opens. */
export function CommandMenu({ sessionId }: { sessionId: string }) {
  return (
    <Menu button={<Icon name="play" />} label="Commands" testId="commands" className="icon-button" end>
      {(close) => <Items sessionId={sessionId} close={close} />}
    </Menu>
  );
}

function Items({ sessionId, close }: { sessionId: string; close: () => void }) {
  const { known, problem } = useCommands(serverOf(sessionId), { session: sessionId });
  const full = useSyncExternalStore(subscribeScreen, () => isFull(getScreen(), sessionId));
  const buttons = known?.commands.filter(({ when }) => when === "button") ?? [];
  return (
    <div role="menu" aria-label="Commands" className="menu-items command-items">
      {buttons.map((command) => (
        <button key={command.id} type="button" role="menuitem" data-testid="command-run" data-name={command.name} disabled={full && command.allowed} onClick={() => { close(); click(sessionId, command); }}>
          <span>{shown(command.name)}<small className="code-order">{shown(command.command)}</small></span>
          {!command.allowed && <span className="status needs_you">Needs your yes</span>}
        </button>
      ))}
      {!known && <p className="form-note" role="status">{problem ?? "Loading"}</p>}
      {known && buttons.length === 0 && <p className="form-note">This project has no buttons yet, such as Dev, Test or Build.</p>}
      {full && buttons.length > 0 && <p className="form-note">Close a terminal first.</p>}
      {known && <button type="button" role="menuitem" className="apart" data-testid="commands-edit" onClick={() => { close(); openOf(sessionId); }}><span>{buttons.length === 0 ? "Add a command" : "Edit commands"}</span></button>}
    </div>
  );
}

/** The same in the terminal, where they end up. */
export function CommandRow({ sessionId, full }: { sessionId: string; full: boolean }) {
  const { known } = useCommands(serverOf(sessionId), { session: sessionId });
  const buttons = known?.commands.filter(({ when }) => when === "button") ?? [];
  if (buttons.length === 0) return null;
  return (
    <div className="command-row" role="group" aria-label="Commands">
      {buttons.map((command) => (
        <button key={command.id} type="button" className="secondary" data-testid="command-button" data-name={command.name} title={shown(command.command)} disabled={full && command.allowed} onClick={() => click(sessionId, command)}>
          {shown(command.name)}{!command.allowed && <span className="status needs_you">Needs your yes</span>}
        </button>
      ))}
    </div>
  );
}
