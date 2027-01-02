import type { CodeAccount, CodeProject } from "@ade/client";
import { useEffect, useState } from "react";
import { accountName, hostName, problemWords } from "./account-words.ts";
import { client } from "./core.ts";
import { Dialog } from "./dialog.tsx";
import { viewKey, type Followed } from "./issue-lists.ts";
import { follow } from "./issue-store.ts";
import { shown } from "./page.tsx";
import { plain } from "./session-list.ts";

/** Which projects are on the left. The choice stays on this computer. */
export function FollowDialog({ accounts, followed, most, close }: { accounts: CodeAccount[]; followed: Followed[]; most: number; close: () => void }) {
  const good = accounts.filter(({ state }) => state === "ok");
  const [chosen, setChosen] = useState(followed);
  const [query, setQuery] = useState("");
  const toggle = (project: Followed) => setChosen((old) => (old.some((one) => viewKey(one) === viewKey(project)) ? old.filter((one) => viewKey(one) !== viewKey(project)) : [...old, project]));
  return (
    <Dialog name="issue-projects" wide title="Projects" about={`Their issues are in All issues. At most ${most}.`} close={close}>
      <input type="text" className="value-field" data-testid="issue-projects-search" placeholder="Search projects" aria-label="Search projects" spellCheck={false} onInput={(event) => setQuery(event.currentTarget.value)} />
      <div className="follow-lists">
        {good.map((account) => <Of key={account.id} account={account} query={query} chosen={chosen} full={chosen.length >= most} toggle={toggle} />)}
      </div>
      <div className="dialog-actions">
        <p className="form-note apart" role="status">{chosen.length} chosen</p>
        <button type="button" className="refuse" onClick={close}>Cancel</button>
        <button type="button" className="primary" data-testid="issue-projects-save" onClick={() => { follow(chosen); close(); }}>Save</button>
      </div>
    </Dialog>
  );
}

function Of({ account, query, chosen, full, toggle }: { account: CodeAccount; query: string; chosen: Followed[]; full: boolean; toggle: (project: Followed) => void }) {
  const [projects, setProjects] = useState<CodeProject[]>([]);
  const [next, setNext] = useState<string | null>(null);
  const [busy, setBusy] = useState(true);
  const [problem, setProblem] = useState("");
  const load = (page: string | null) => {
    setBusy(true);
    client.home.codeProjects(account.id, page).then((answer) => {
      setProjects((old) => [...old, ...answer.projects.filter(({ path }) => page === null || !old.some((one) => one.path === path))]);
      setNext(answer.next);
      setBusy(false);
      setProblem("");
    }, (error: unknown) => {
      setBusy(false);
      setProblem(problemWords(error, account.kind));
    });
  };
  useEffect(() => load(null), []);
  const isChosen = (path: string) => chosen.some((one) => viewKey(one) === viewKey({ account: account.id, path }));
  // What was chosen is there, also when it is not on a page that is loaded.
  const paths = [...new Set([...chosen.filter((one) => one.account === account.id).map(({ path }) => path), ...projects.filter(({ archived }) => !archived).map(({ path }) => path)])];
  const found = paths.filter((path) => plain(path).includes(plain(query.trim())));
  return (
    <section>
      <h3>{hostName(account.kind)}, {shown(accountName(account))}</h3>
      {problem && <p className="form-note error" role="alert">{problem}</p>}
      {found.length > 0 && (
        <ul className="import-rows">
          {found.map((path) => (
            <li key={path}>
              <label><input type="checkbox" data-testid="issue-projects-one" data-path={path} checked={isChosen(path)} disabled={full && !isChosen(path)} onChange={() => toggle({ account: account.id, path })} /><span className="code-order">{shown(path)}</span></label>
            </li>
          ))}
        </ul>
      )}
      {found.length === 0 && !busy && !problem && <p className="form-note">{query === "" ? "This account has no project." : "No project that is loaded has this name."}</p>}
      {busy ? <p className="form-note">Loading</p> : next !== null && <button type="button" className="quiet-button" onClick={() => load(next)}>Show more</button>}
    </section>
  );
}
