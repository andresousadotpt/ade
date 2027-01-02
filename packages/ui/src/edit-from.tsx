import type { SessionView } from "@ade/client";
import { useSyncExternalStore } from "react";
import { openBack } from "./app.ts";
import type { OwnRow } from "./back-dialog.tsx";
import { client } from "./core.ts";
import { Icon } from "./icons.tsx";

/** The user can go back to this message now. */
function mayEdit(view: SessionView, row: OwnRow): boolean {
  const session = client.session(view.id);
  return session !== undefined && session.live && session.status === "done" && !session.side && !session.link && !row.outside && view.state.back !== undefined
    && client.isConnected(view.id) && client.waiting(view.id).messages.length === 0 && view.turns.all?.some(({ start }) => start === row.index) === true;
}

/** Beside an own message, when the mouse is over it. It is drawn again only when it comes or goes. */
export function EditFrom({ view, row }: { view: SessionView; row: OwnRow }) {
  const may = useSyncExternalStore(client.onFrame, () => mayEdit(view, row));
  return may && <button type="button" className="icon-button edit-from" data-testid="edit-from-here" aria-label="Edit from here" title="Edit from here" onClick={() => openBack({ sessionId: view.id, row })}><Icon name="edit" size={14} /></button>;
}
