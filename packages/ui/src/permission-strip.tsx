import { useState } from "react";
import { showHidden } from "./hidden-characters.ts";
import { client, useConnected, useSession } from "./core.ts";
import { Icon } from "./icons.tsx";

/** Above the field for messages: what this agent does without asking, and the way out of it. */
export function PermissionStrip({ sessionId }: { sessionId: string }) {
  const session = useSession(sessionId);
  const connected = useConnected(sessionId);
  const [problem, setProblem] = useState("");
  if (session?.permission !== "edits") return null;
  const end = () => void client.askAgain(sessionId).catch((error: unknown) => setProblem(error instanceof TypeError ? "The server did not answer" : (error as Error).message));
  return (
    <section className="helpers" aria-label="Permission" data-testid="permission-strip">
      <div className="helper-line">
        <Icon name="shield" /><span className="cut">{showHidden(problem).text || (session.guarded ? "Would edit files in its copy without asking, but this session has text of other people" : "Edits files in its copy without asking")}</span>
        <button type="button" className="secondary" data-testid="ask-again" disabled={!connected} onClick={end}>Ask again</button>
      </div>
    </section>
  );
}
