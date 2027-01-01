import type { Computer, Copy } from "@ade/client";
import { useCallback, useEffect, useRef, useState, useSyncExternalStore } from "react";
import { nameWithKey } from "./backup-names.ts";
import { client, useServers } from "./core.ts";
import { Dialog } from "./dialog.tsx";
import { Icon } from "./icons.tsx";
import { shortPath } from "./links.ts";
import { shown, words, type Section } from "./page.tsx";
import { serverName } from "./server-words.ts";
import { copyInUse, copyState, removal, space } from "./settings-pages.ts";

// The separate copies of a server, in Settings for this computer and on the page of each server.

export type Copies = ReturnType<typeof useCopies>;
/** Asks the server at once. */
export function useCopies(server: string) {
  const connected = useSyncExternalStore(client.subscribeConnected, () => client.server(server)?.isConnected() ?? false);
  const sessions = useSyncExternalStore(client.subscribeSessions, client.sessions);
  const [answer, setAnswer] = useState<Computer>();
  const [problem, setProblem] = useState("");
  const [removing, setRemoving] = useState<string>();
  const [removed, setRemoved] = useState("");
  const load = useCallback(() => client.at(server).computer().then((next) => {
    setAnswer(next);
    setProblem("");
    return next;
  }), [server]);
  const tryLoad = useCallback(() => void load().catch((error: unknown) => setProblem(words(error))), [load]);
  useEffect(() => {
    if (connected) tryLoad();
  }, [connected, tryLoad]);
  return { server, answer, problem, load, tryLoad, sessions, removing, setRemoving, removed, setRemoved };
}

/** Null when the size of one of them is not known. */
export const copiesSpace = (copies: readonly Copy[]): number | null => (copies.some(({ bytes }) => bytes === null) ? null : copies.reduce((sum, { bytes }) => sum + bytes!, 0));

export function copiesSection({ answer, sessions, setRemoving, removed }: Copies): Section {
  const copies = answer?.copies ?? [];
  return {
    title: "Separate copies",
    rows: copies.map((copy) => {
      const session = sessions.find(({ id }) => id === copy.sessionId);
      const busy = copyInUse(session);
      return {
        id: copy.path, name: copy.project, words: "separate copies worktree", icon: <Icon name="branch" />,
        about: [copy.branch ?? "No branch", space(copy.bytes), session?.title ?? "No session"].join(", "),
        state: busy ? { words: "Its session is working", tone: "info" } : copyState(copy),
        control: (
          <button type="button" className="secondary" data-testid="copy-remove" data-path={copy.path} disabled={busy} aria-label={`Delete the copy ${shown(copy.branch ?? copy.project)}`} onClick={() => setRemoving(copy.path)}>Delete</button>
        ),
      };
    }),
    note: (
      <>
        <p className="settings-note" role="status" data-testid="copy-removed">{removed}</p>
        {copies.length === 0 && <p className="settings-note">There are none. ADE makes one when you start a session with "New worktree".</p>}
      </>
    ),
  };
}

/** Says what would be lost before it deletes anything, from what the server knows now and not from the list. */
export function RemoveCopy({ copies, path }: { copies: Copies; path: string }) {
  const { server, load, sessions, setRemoving, setRemoved } = copies;
  const servers = useServers();
  const there = servers.find(({ key }) => key === server);
  /** With its key when another one has the same name. */
  const on = there && servers.length > 1 ? ` on ${nameWithKey(there.id ?? "", serverName(there), servers)}` : "";
  const [copy, setCopy] = useState<Copy>();
  const [problem, setProblem] = useState("");
  const [busy, setBusy] = useState(true);
  const keep = useRef<HTMLButtonElement>(null);
  const close = () => setRemoving(undefined);
  const look = useCallback(async () => {
    setBusy(true);
    try {
      const next = (await load()).copies.find((c) => c.path === path);
      setCopy(next);
      if (!next) setProblem("This copy is not there any more.");
    } catch (error) {
      setCopy(undefined);
      setProblem(words(error));
    }
    setBusy(false);
  }, [load, path]);
  useEffect(() => {
    // Enter must not delete anything by accident.
    keep.current!.focus();
    setRemoved("");
    void look();
  }, [look]);

  const title = sessions.find(({ id }) => id === copy?.sessionId)?.title;
  const facts = copy && removal({ ...copy, branch: copy.branch && shown(copy.branch) }, title && shown(title));
  const remove = async () => {
    setBusy(true);
    setProblem("");
    try {
      await client.at(server).removeCopy(path, facts!.lose);
    } catch (error) {
      setProblem(words(error));
      // Something may have changed since the question, and then it must be asked again.
      return look();
    }
    setRemoved(copy!.branch ? `The copy is deleted. The branch ${shown(copy!.branch)} is still there.` : "The copy is deleted.");
    close();
    copies.tryLoad();
  };
  return (
    <Dialog name="copy-question" title="Delete this separate copy?" about={copy ? `${shown([copy.project, copy.branch].filter(Boolean).join(", "))}${on}` : ""} close={close}>
      <p className="copy-path code-order">{shown(shortPath(path))}</p>
      {!facts ? !problem && <p className="status running">Looking for changes that are not committed</p> : (
        <>
          <div className={facts.lose ? "copy-loss lose" : "copy-loss"} data-testid="copy-loss">
            <p>{facts.loss}</p>
            {facts.names.length > 0 && (
              <ul>
                {facts.names.map((name) => <li key={name} className="code-order">{shown(name)}</li>)}
                {facts.more > 0 && <li className="more">and {facts.more} more</li>}
              </ul>
            )}
          </div>
          <p className="form-note">Files that Git ignores, such as .env, are deleted too.</p>
          <p data-testid="copy-stays">{facts.stays}</p>
        </>
      )}
      {problem && <p className="dialog-error" role="alert">{problem}</p>}
      <div className="dialog-actions">
        {facts && <button type="button" className="secondary error" data-testid="copy-remove-sure" disabled={busy} onClick={() => void remove()}>{facts.button}</button>}
        <button ref={keep} type="button" className="primary" data-testid="copy-keep" onClick={close}>Keep copy</button>
      </div>
    </Dialog>
  );
}
