import { useEffect, useState } from "react";
import { openWatch } from "./app.ts";
import { client, useConnected, useSession } from "./core.ts";
import { Icon } from "./icons.tsx";
import { numberName } from "./issue-lists.ts";
import { OpenPage } from "./open-page.tsx";
import { words } from "./page.tsx";
import { canWatch, othersWords, requestOf, requestPage, watchOf, watchWords } from "./watch-words.ts";
import { accountsFor, askAgain, useWatches } from "./watches.ts";

/** In the menu of a session that belongs to a request. */
export function WatchItem({ sessionId, close }: { sessionId: string; close: () => void }) {
  const session = useSession(sessionId);
  const { watches, accounts } = useWatches();
  const item = session && canWatch(session) ? requestOf(session) : undefined;
  if (!item || accountsFor(item, accounts).length === 0) return null;
  const watch = watchOf(watches, sessionId, client.servers());
  const isOn = watch !== undefined && watch.ended === null && watch.item.number === item.number && watch.item.project === item.project;
  return isOn
    ? <button type="button" role="menuitem" data-testid="watch-stop-menu" onClick={() => { close(); void client.home.stopWatch(watch.id).catch(() => {}); }}>Stop watching {numberName(item)}</button>
    : <button type="button" role="menuitem" data-testid="watch-menu" onClick={() => { close(); openWatch(sessionId); }}>Watch {numberName(item)}</button>;
}

/** Above the field for messages. */
export function WatchStrip({ sessionId }: { sessionId: string }) {
  const session = useSession(sessionId);
  const connected = useConnected("");
  const { watches } = useWatches();
  const [problem, setProblem] = useState("");
  const has = session !== undefined && requestOf(session) !== undefined;
  useEffect(() => { if (has && connected) askAgain(); }, [has, connected]);
  const watch = has ? watchOf(watches, sessionId, client.servers()) : undefined;
  if (!watch) return null;
  return (
    <section className="helpers" aria-label="Watched request" data-testid="watch-strip" data-ended={watch.ended ?? undefined}>
      <div className="helper-line limit-line">
        <Icon name="request" /><span className="cut" role="status" title={watchWords(watch)}>{problem || watchWords(watch)}</span>
        {watch.others > 0 && watch.ended === null && <OpenPage testId="watch-others" address={requestPage(watch.item)}>{othersWords(watch.others)}</OpenPage>}
        <button type="button" className="secondary" data-testid="watch-stop" disabled={!connected} onClick={() => void client.home.stopWatch(watch.id).then(() => setProblem(""), (error: unknown) => setProblem(words(error)))}>{watch.ended === null ? "Stop" : "Close"}</button>
      </div>
    </section>
  );
}
