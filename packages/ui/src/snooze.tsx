import { useState } from "react";
import { getNow, useNow } from "./clock.ts";
import { client, useConnected, useSession } from "./core.ts";
import { Dialog } from "./dialog.tsx";
import { Icon } from "./icons.tsx";
import { untilWords } from "./limit-words.ts";
import { fieldTime, laters, LONGEST, ownTime } from "./snooze-words.ts";

/** Asks until when a session is out of the way. */
export function SnoozeDialog({ sessionId, close }: { sessionId: string; close: () => void }) {
  const connected = useConnected(sessionId);
  const now = useNow();
  const [own, setOwn] = useState(() => fieldTime(laters(getNow()).find(({ id }) => id === "tomorrow")!.until));
  const [problem, setProblem] = useState("");
  const [busy, setBusy] = useState(false);
  const send = async (until: number) => {
    setBusy(true);
    const problem = await client.snooze(sessionId, until);
    setBusy(false);
    if (problem === "") close();
    else setProblem(problem);
  };
  const sendOwn = () => {
    const time = ownTime(own, Date.now());
    if ("problem" in time) setProblem(time.problem);
    else void send(time.until);
  };
  const off = busy || !connected;
  return (
    <Dialog name="snooze-dialog" title="Snooze" about="It comes back earlier when it needs you or fails" close={close}>
      <div className="snooze">
        {laters(now).map(({ id, name, until }) => (
          <button key={id} type="button" className="snooze-choice" data-testid="snooze-choice" data-value={id} disabled={off} onClick={() => void send(id === "hour" ? Date.now() + 60 * 60_000 : until)}>
            <span>{name}</span><small>{untilWords(until, now)}</small>
          </button>
        ))}
        <form className="snooze-own" noValidate onSubmit={(event) => { event.preventDefault(); sendOwn(); }}>
          <label htmlFor="snooze-time">Another time</label>
          <input id="snooze-time" type="datetime-local" data-testid="snooze-time" value={own} min={fieldTime(now)} max={fieldTime(now + LONGEST)} onChange={(event) => { setOwn(event.currentTarget.value); setProblem(""); }} />
          <button type="submit" className="secondary" data-testid="snooze-own" disabled={off}>Snooze</button>
        </form>
        {(problem !== "" || !connected) && <p className="status needs_you" role="alert">{problem || "Its server is away"}</p>}
      </div>
    </Dialog>
  );
}

/** Above the field for messages, so that nobody wonders where the session is in the list. */
export function SnoozeStrip({ sessionId }: { sessionId: string }) {
  const session = useSession(sessionId);
  const connected = useConnected(sessionId);
  const now = useNow();
  const [problem, setProblem] = useState("");
  if (!session?.snoozed || session.settled) return null;
  return (
    <section className="helpers" aria-label="Snoozed" data-testid="snooze-strip">
      <div className="helper-line limit-line">
        <Icon name="clock" /><span className="cut" role="status">{problem || `Snoozed until ${untilWords(session.snoozed.until, now)}`}</span>
        <button type="button" className="secondary" data-testid="wake" disabled={!connected} onClick={() => void client.snooze(sessionId, null).then(setProblem)}>Wake</button>
      </div>
    </section>
  );
}
