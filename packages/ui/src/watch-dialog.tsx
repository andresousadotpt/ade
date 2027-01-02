import { serverOf } from "@ade/client";
import { useState } from "react";
import { AccountMenu } from "./account-menu.tsx";
import { accountName } from "./account-words.ts";
import { AppIcon } from "./app-icon.tsx";
import { client, useConnected, useSession } from "./core.ts";
import { Dialog } from "./dialog.tsx";
import { numberName } from "./issue-lists.ts";
import { shown, words } from "./page.tsx";
import { placeOf, requestOf } from "./watch-words.ts";
import { accountsFor, askAgain, useWatches } from "./watches.ts";
import "./issues.css";

/** What ADE looks for, and what that does to the session. */
export default function WatchDialog({ sessionId, close }: { sessionId: string; close: () => void }) {
  const session = useSession(sessionId);
  const connected = useConnected("");
  const { accounts } = useWatches();
  const [everyone, setEveryone] = useState(false);
  const [chosen, setChosen] = useState<string>();
  const [problem, setProblem] = useState("");
  const [busy, setBusy] = useState(false);
  // The one that it had when it opened.
  const [item] = useState(() => session && requestOf(session));
  if (!session || !item) return null;
  const all = accountsFor(item, accounts);
  const account = all.find(({ id }) => id === chosen) ?? all[0];
  const start = async () => {
    const place = placeOf(sessionId, client.servers());
    if (!place || !account) return;
    setBusy(true);
    setProblem("");
    try {
      await client.home.watchCode({ ...place, account: account.id, project: item.project, number: item.number, everyone });
      askAgain();
      close();
    } catch (error) {
      setProblem(words(error));
      setBusy(false);
    }
  };
  return (
    <Dialog name="watch-dialog" title={`Watch ${numberName(item)}`} about={shown(item.project)} close={close}>
      <form className="variable-form watch-form" onSubmit={(event) => { event.preventDefault(); void start(); }}>
        <p className="form-note">ADE looks at it every 2 minutes{serverOf(sessionId) === "" ? "" : ", from this computer"}. When the session has nothing else to do, its agent gets new comments, checks that failed, and conflicts. Comments of this account itself don't count. It also gets the title, the branch and what the checks say, whoever wrote them. ADE tells it to send nothing by itself.</p>
        {!session.guarded && <p className="form-note warning" data-testid="watch-guard">This session will ask before each command from then on, for good, because other people write these texts.</p>}
        {all.length > 1 && account && (
          <ul className="facts"><li><AppIcon app={item.app} /><span>It looks as <strong className="code-order">{shown(accountName(account))}</strong></span><AccountMenu accounts={all} account={account} pick={({ id }) => setChosen(id)} /></li></ul>
        )}
        <label className="request-draft"><input type="checkbox" data-testid="watch-everyone" checked={everyone} disabled={busy} onChange={(event) => setEveryone(event.currentTarget.checked)} />Also comments of people outside the project</label>
        {everyone && <p className="form-note warning">Anybody who can comment there can then give your agent work, and that costs money. At most 10 messages a day.</p>}
        <p className="form-note error" role="alert" data-testid="watch-error">{problem}</p>
        <div className="dialog-actions">
          <button type="button" className="refuse" disabled={busy} onClick={close}>Cancel</button>
          <button type="submit" className="primary" data-testid="watch-start" disabled={busy || !connected || !account}>{busy ? "Looking at it" : "Watch"}</button>
        </div>
      </form>
    </Dialog>
  );
}
