import { useAgentName, useCard } from "../src/use-card.ts";
import { Icon } from "../src/icons.tsx";
import { QuestionCard } from "../src/question.tsx";
import { showHidden } from "../src/hidden-characters.ts";
import { list } from "../src/variables.ts";

/** A question can be answered here. Values and commands with secrets can't: the phone's door has no such request. */
export function OpenCard({ sessionId }: { sessionId: string }) {
  const row = useCard(sessionId);
  const agent = useAgentName(sessionId);
  if (!row) return null;
  if (row.type === "question") return <QuestionCard key={`${sessionId}:${row.id}`} sessionId={sessionId} row={row} />;
  const value = row.type === "secret";
  return (
    <section className="question-card elsewhere" data-testid={value ? "secret-card" : "command-card"} role="status">
      <Icon name={value ? "key" : "alert"} size={20} />
      <div>
        <h2>{agent} {value ? `needs ${showHidden(row.name).text}` : `wants to run a command with ${showHidden(list(row.names)).text}`}</h2>
        <p>Answer this on your computer</p>
      </div>
    </section>
  );
}
