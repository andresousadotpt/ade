import { useState } from "react";
import { client } from "./core.ts";
import { Dialog } from "./dialog.tsx";
import { words } from "./page.tsx";

/** Asks before this computer leaves the group. */
export function LeaveQuestion({ close }: { close: () => void }) {
  const [problem, setProblem] = useState("");
  const [busy, setBusy] = useState(false);
  const leave = () => {
    setBusy(true);
    setProblem("");
    client.home.leaveGroup().then(close, (error: unknown) => { setBusy(false); setProblem(words(error)); });
  };
  return (
    <Dialog name="leave-question" title="Leave the group?" about="All other servers go away from this app" close={close}>
      <p>Nothing is deleted on the other computers. To come back, this one needs a new invitation.</p>
      <p className="dialog-error" role="alert">{problem}</p>
      <div className="dialog-actions">
        <button type="button" className="secondary error" data-testid="group-leave-sure" disabled={busy} onClick={leave}>Leave</button>
        <button type="button" className="primary" onClick={close}>Stay</button>
      </div>
    </Dialog>
  );
}
