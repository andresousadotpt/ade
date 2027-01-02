import { serverOf, type Row, type WayBack } from "@ade/client";
import { useEffect, useState } from "react";
import { putBack } from "./composer-text.ts";
import { agentName, client, useConnected, useSession } from "./core.ts";
import { Dialog } from "./dialog.tsx";
import { Icon } from "./icons.tsx";
import { shown, words } from "./page.tsx";
import "./servers.css";
import "./back.css";

export type OwnRow = Extract<Row, { type: "user" }>;

const HOW = { changed: "Changes back", back: "Comes back", gone: "Is deleted" } as const;
const files = (count: number): string => (count === 1 ? "1 file" : `${count} files`);

/** What happens when the user edits an earlier message, before it happens. docs/going-back.md is the contract. */
export default function BackDialog({ sessionId, row, close }: { sessionId: string; row: OwnRow; close: () => void }) {
  const session = useSession(sessionId);
  const connected = useConnected(sessionId);
  const [way, setWay] = useState<WayBack>();
  const [put, setPut] = useState(false);
  const [problem, setProblem] = useState("");
  const [busy, setBusy] = useState(false);
  const look = () => client.wayBack(sessionId, row.index).then(setWay);
  useEffect(() => void look().catch((error: unknown) => setProblem(words(error))), []);
  const agent = shown(agentName(session?.agent ?? "", serverOf(sessionId)));
  const all = way?.files;
  const count = all ? all.changed.length + all.more : 0;
  const go = async () => {
    setBusy(true);
    setProblem("");
    try {
      await client.goBack(sessionId, row, way!.last, put && all ? all.now : null);
    } catch (error) {
      const problem = words(error);
      // With the new list, when the files are not as it said.
      await look().catch(() => {});
      setProblem(problem);
      setBusy(false);
      return;
    }
    close();
    putBack(sessionId, { ...row, images: row.images ?? [], when: "after_turn" });
  };
  return (
    <Dialog name="back" title="Edit from here" about={shown(row.text) || "A message with an image"} close={close}>
      <form className="variable-form" onSubmit={(event) => { event.preventDefault(); void go(); }}>
        <p className="form-note">This message and all that came after it leave the chat. Your text is in the message box again, and goes to {agent} when you send it.</p>
        {way && <p className="form-note" data-testid="back-agent" data-value={way.agent}>{way.agent === "same" ? `${agent} then knows what it knew before this message.` : way.agent === "new" ? `${agent} begins anew.` : `${agent} can't go back to this point. So it begins anew and gets the text of the chat until here. It no longer knows what it read or thought.`}</p>}
        {!way && !problem && <p className="form-note" aria-busy>Looking at the files</p>}
        {all && count > 0 && (
          <div className="server-ways" role="radiogroup" aria-label="The files">
            <label className="server-way"><input type="radio" name="back-files" data-testid="back-files" data-value="keep" checked={!put} disabled={busy} onChange={() => setPut(false)} /><span>Keep the files as they are</span></label>
            <label className="server-way"><input type="radio" name="back-files" data-testid="back-files" data-value="put" checked={put} disabled={busy} onChange={() => setPut(true)} /><span>Put the files back, too<small>{files(count)} {count === 1 ? "becomes as it was" : "become as they were"} right before this message</small></span></label>
          </div>
        )}
        {all && count > 0 && put && (
          <>
            <ul className="back-list" data-testid="back-list" tabIndex={0} aria-label="Files that change">
              {all.changed.map(({ path, how }) => <li key={path} data-how={how}><Icon name="file" /><span className="code-order" title={shown(path)}>{shown(path)}</span><small>{HOW[how]}</small></li>)}
              {all.more > 0 && <li><span>and {all.more} more</span></li>}
            </ul>
            <p className="form-note warning" data-testid="back-warning">What you changed in these files since then is lost, too.</p>
            {all.stay.length + all.stayMore > 0 && <p className="form-note" data-testid="back-stay">These stay as they are, or stay gone, because ADE didn't note what was in them: <span className="code-order">{all.stay.map(shown).join(", ")}</span>{all.stayMore > 0 && ` ${all.stay.length > 0 ? "and " : ""}${files(all.stayMore)}${all.stay.length > 0 ? " more" : " with a secret in the name"}`}</p>}
          </>
        )}
        {all && count === 0 && <p className="form-note" data-testid="back-none">No file is different since then.</p>}
        {way && !all && <p className="form-note" data-testid="back-why">The files stay as they are. {shown(way.why ?? "")}.</p>}
        <p className="form-note">What the agent did outside of this folder stays, such as a push, a message or an installed program. Commits stay, too.</p>
        <p className="form-note error" role="alert" data-testid="back-error">{problem}</p>
        <div className="dialog-actions">
          <button type="button" className="refuse" disabled={busy} onClick={close}>Cancel</button>
          <button type="submit" className="primary" data-testid="back-go" disabled={busy || !connected || !way}>{busy ? "Going back" : put && count > 0 ? `Edit and put ${files(count)} back` : "Edit"}</button>
        </div>
      </form>
    </Dialog>
  );
}
