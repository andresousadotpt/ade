import { useSyncExternalStore } from "react";
import { Ask } from "../src/ask.tsx";
import { client, useSession } from "../src/core.ts";
import { useAgentName, useCard } from "../src/use-card.ts";
import { Icon } from "../src/icons.tsx";
import { QuestionCard } from "../src/question.tsx";
import { showHidden } from "../src/hidden-characters.ts";
import { list } from "../src/variables.ts";

/** What waits the longest. An approval and a question can be answered here. Values and commands with secrets can't: the phone's door has no such request. */
export function OpenCard({ sessionId }: { sessionId: string }) {
  const row = useCard(sessionId);
  const own = useAgentName(sessionId);
  const link = useSession(sessionId)?.link;
  const agent = link ? showHidden(link.name).text : own;
  const ask = useSyncExternalStore(client.onFrame, () => client.ask(sessionId));
  // The key keeps a touch for one approval from ever reaching another.
  if (ask && !(row && row.index < ask.index)) return <Ask key={`${sessionId}:${ask.id}`} sessionId={sessionId} row={ask} />;
  if (!row) return null;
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
