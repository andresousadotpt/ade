import { useEffect, useSyncExternalStore } from "react";
import { Ask } from "../src/ask.tsx";
import { client, useSession } from "../src/core.ts";
import { firstHere, sawAsk } from "../src/own-answer.ts";
import { useAgentName } from "../src/use-card.ts";
import { Icon } from "../src/icons.tsx";
import { QuestionCard } from "../src/question.tsx";
import { showHidden } from "../src/hidden-characters.ts";
import { list } from "../src/variables.ts";

/** What waits the longest of what can be answered here. An approval and a question can be answered here. Values and commands with secrets can't: the phone's door has no such request. */
export function OpenCard({ sessionId }: { sessionId: string }) {
  const row = useSyncExternalStore(client.onFrame, () => firstHere(sessionId));
  const own = useAgentName(sessionId);
  const link = useSession(sessionId)?.link;
  const agent = link ? showHidden(link.name).text : own;
  const ask = row?.type === "ask" ? row.id : undefined;
  useEffect(() => {
    const card = ask === undefined ? null : document.querySelector(".chat > .card");
    if (!card) return;
    // With a keyboard, a phone on its side has no room for it.
    const observer = new IntersectionObserver((looks) => { if (looks.some((look) => look.isIntersecting)) sawAsk(sessionId, ask!); });
    observer.observe(card);
    return () => observer.disconnect();
  }, [sessionId, ask]);
  if (!row) return null;
  // The key keeps a touch for one approval from ever reaching another.
  if (row.type === "ask") return <Ask key={`${sessionId}:${row.id}`} sessionId={sessionId} row={row} />;
  if (row.type === "question") return <QuestionCard key={`${sessionId}:${row.id}`} sessionId={sessionId} row={row} />;
  if (row.type === "proposal") {
    return (
      <section className="question-card elsewhere" data-testid="proposal-card" role="status">
        <Icon name="request" size={20} />
        <div>
          <h2>{agent} wrote {row.what === "request" ? "a pull request" : "an answer"} for you to send</h2>
          <p>Look at it and send it on your computer</p>
        </div>
      </section>
    );
  }
  const value = row.type === "secret";
  const wants = row.type === "secret" ? `needs ${showHidden(row.name).text}` : row.helper ? "wants to let an agent work here" : row.names.length > 0 ? `wants to run a command with ${showHidden(list(row.names)).text}` : row.write === undefined ? "wants to run a command here" : `wants to write ${showHidden(row.write).text} here`;
  return (
    <section className="question-card elsewhere" data-testid={value ? "secret-card" : "command-card"} role="status">
      <Icon name={value ? "key" : "alert"} size={20} />
      <div>
        <h2>{agent} {wants}</h2>
        <p>Answer this on your computer</p>
      </div>
    </section>
  );
}
