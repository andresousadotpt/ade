import { useNow } from "./clock.ts";
import { client, useConnected, useSession } from "./core.ts";
import { Icon } from "./icons.tsx";
import { limitWords } from "./limit-words.ts";

/** Above the field for messages: a limit ended the turn, and what the user can do about it. */
export function LimitStrip({ sessionId }: { sessionId: string }) {
  const session = useSession(sessionId);
  const connected = useConnected(sessionId);
  const now = useNow();
  const limit = session?.limit;
  if (!limit) return null;
  const { text, at } = limitWords(limit, now);
  return (
    <section className="helpers" aria-label="Limit" data-testid="limit-strip" data-waits={limit.waits || undefined}>
      <div className="helper-line limit-line">
        <Icon name="clock" /><span className="cut" role="status">{text}</span>
        <button type="button" className="secondary" data-testid="limit-now" disabled={!connected} onClick={() => client.afterLimit(sessionId, "now")}>Try again</button>
        {limit.waits && <button type="button" className="secondary" data-testid="limit-rest" disabled={!connected} onClick={() => client.afterLimit(sessionId, "rest")}>Don't continue</button>}
        {at && <button type="button" className="secondary" data-testid="limit-wait" disabled={!connected} onClick={() => client.afterLimit(sessionId, "wait")}>Continue at {at}</button>}
      </div>
    </section>
  );
}
