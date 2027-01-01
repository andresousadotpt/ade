import type { BackupState } from "@ade/client";
import { useEffect, useRef, useState, type FormEvent } from "react";
import { client } from "./core.ts";
import { Dialog } from "./dialog.tsx";
import { words } from "./page.tsx";

/** Where the backup goes every day. Saving it makes the first one, so a wrong address is known at once. */
export function RepositoryDialog({ state, close, finish }: { state: BackupState; close: () => void; finish: (said: string, next: BackupState) => void }) {
  const field = useRef<HTMLInputElement>(null);
  const [problem, setProblem] = useState("");
  const [busy, setBusy] = useState(false);
  useEffect(() => field.current!.focus(), []);
  const set = (url: string | null, said: string) => {
    if (busy) return;
    setProblem("");
    setBusy(true);
    client.home.setRepository(url).then((next) => finish(said, next), (error: unknown) => {
      setBusy(false);
      setProblem(words(error));
    });
  };
  const save = (event: FormEvent) => {
    event.preventDefault();
    const url = field.current!.value.trim();
    if (url === "") return setProblem("Type the address of a repository");
    set(url, "The first backup is in the repository.");
  };
  return (
    <Dialog name="repository" title="Save to a Git repository" about="One encrypted file, every day when something changed" close={() => { if (!busy) close(); }}>
      <form className="variable-form" onSubmit={save}>
        <label>Address<input ref={field} type="text" className="value-field" data-testid="repository-url" maxLength={2_000} autoComplete="off" spellCheck={false} placeholder="git@example.com:you/backups.git" defaultValue={state.repository?.url ?? ""} readOnly={busy} onInput={() => setProblem("")} /></label>
        <p className="form-note">Take a private repository that only you can use. git on this computer does the sending, so it must be able to push there without a question. A folder works too, when it was made with git init --bare.</p>
        <p className="form-note">Old versions stay in the history of the repository. Everyone who can read it sees when you save, and how large it is.</p>
        <p className="dialog-error" role="alert" data-testid="repository-problem">{problem}</p>
        <div className="dialog-actions">
          {state.repository && <button type="button" className="secondary apart" data-testid="repository-stop" disabled={busy} onClick={() => set(null, "ADE doesn't save to the repository anymore. What is there stays.")}>Stop saving</button>}
          <button type="button" className="refuse" disabled={busy} onClick={close}>Cancel</button>
          <button type="submit" className="primary" data-testid="repository-save" disabled={busy}>{busy ? "Saving the first backup" : "Save"}</button>
        </div>
      </form>
    </Dialog>
  );
}
