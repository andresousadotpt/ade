import { useEffect, useRef, useState, useSyncExternalStore, type FormEvent, type KeyboardEvent } from "react";
import { closeNewSession, getScreen, openSession, openSignIn, subscribeScreen } from "./app.ts";
import { client } from "./core.ts";
import { newSession, rememberChoices, restoreChoices } from "./drafts.ts";

/** Agent, folder and task. The server checks all three, because the page can't read folders. */
export function NewSession({ canClose }: { canClose: boolean }) {
  const connected = useSyncExternalStore(client.subscribeConnected, client.isConnected);
  const agents = useSyncExternalStore(client.subscribeAgents, client.agents);
  const signedIn = useSyncExternalStore(subscribeScreen, () => getScreen().signedIn);
  const [fields, setFields] = useState(() => {
    restoreChoices();
    return { ...newSession };
  });
  const [error, setError] = useState("");
  const [starting, setStarting] = useState(false);
  const task = useRef<HTMLTextAreaElement>(null);

  const change = (part: Partial<typeof fields>) => {
    Object.assign(newSession, part);
    setFields((old) => ({ ...old, ...part }));
  };
  useEffect(() => task.current!.focus(), []);
  useEffect(() => {
    if (!agents || agents.some(({ id }) => id === newSession.agent)) return;
    change({ agent: agents.length === 1 ? agents[0]!.id : "" });
  }, [agents]);

  const choose = () => {
    window.ade!.pickFolder().then((folder) => {
      if (folder) change({ folder });
    }, () => setError("The folder dialog could not be opened"));
  };

  const ready = connected && !starting && fields.agent !== "" && fields.folder.trim() !== "" && fields.text.trim() !== "";
  const submit = (event?: FormEvent) => {
    event?.preventDefault();
    if (!ready) return;
    const wanted = { agent: fields.agent, folder: fields.folder.trim(), text: fields.text.trim() };
    setStarting(true);
    setError("");
    client.createSession(wanted).then((session) => {
      rememberChoices(wanted);
      openSession(session.id);
    }, (problem: Error) => {
      setError(problem.message);
      setStarting(false);
    });
  };
  const keyDown = (event: KeyboardEvent) => {
    if (event.key === "Enter" && (event.metaKey || event.ctrlKey) && !event.nativeEvent.isComposing) submit(event);
  };

  const none = agents?.length === 0;
  return (
    <section className="chat new" aria-label="New session">
      <form className="new-session" onSubmit={submit}>
        <h1>What should the agent do?</h1>
        <label>
          <span>Task</span>
          <textarea
            ref={task} data-testid="new-session-text" rows={4} spellCheck={false} readOnly={starting}
            value={fields.text} onChange={(e) => change({ text: e.target.value })} onKeyDown={keyDown}
          />
        </label>
        <label>
          <span>Folder</span>
          <span className="with-button">
            <input
              data-testid="new-session-folder" type="text" spellCheck={false} readOnly={starting} placeholder="The full path of a folder"
              value={fields.folder} onChange={(e) => change({ folder: e.target.value })}
            />
            <button type="button" className="secondary" data-testid="new-session-choose" disabled={starting} onClick={choose}>Choose</button>
          </span>
        </label>
        <div className="field">
          <label htmlFor="new-session-agent">Agent</label>
          <span className="with-button">
            <select id="new-session-agent" data-testid="new-session-agent" disabled={starting || !agents?.length} value={fields.agent} onChange={(e) => change({ agent: e.target.value })}>
              {agents?.map(({ id, name }) => <option key={id} value={id}>{name}</option>)}
              {!agents?.length ? <option value={fields.agent}>{none ? "None" : "Loading"}</option>
                : fields.agent === "" && <option value="" disabled>Choose an agent</option>}
            </select>
            <button
              type="button" className="secondary" data-testid="new-session-sign-in" disabled={!connected || starting || !agents?.some(({ id }) => id === fields.agent)}
              onClick={() => openSignIn(fields.agent)}
            >
              Sign in
            </button>
            {signedIn !== undefined && signedIn === fields.agent && <span className="status allowed" data-testid="signed-in">Signed in</span>}
          </span>
        </div>
        <p className="form-note">The agent works with the rights of your account. What it does without asking also depends on its own settings.</p>
        {none && <p className="form-note warning">The server has no agents. Start ADE with ADE_AGENTS set to the path of your agents file.</p>}
        <p className="form-note error" role="alert" data-testid="new-session-error">{error}</p>
        <div className="form-actions">
          <button type="submit" className="primary" data-testid="new-session-start" disabled={!ready}>{starting ? "Starting" : "Start"}</button>
          {canClose && <button type="button" className="secondary" onClick={closeNewSession}>Cancel</button>}
          <span className="form-note">{connected ? "" : "Reconnecting"}</span>
        </div>
      </form>
    </section>
  );
}
