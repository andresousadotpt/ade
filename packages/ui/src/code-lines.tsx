import type { CodeLine } from "@ade/client";
import { shown } from "./page.tsx";

const SIGN: Record<CodeLine["kind"], string> = { same: "", added: "+", removed: "−" };
const WORDS: Partial<Record<CodeLine["kind"], string>> = { added: "Added", removed: "Removed" };

/** The lines that a comment is about, with the number that each has after the change, or had before it. */
export function CodeLines({ lines }: { lines: readonly CodeLine[] }) {
  return (
    <div className="code-lines code-order" data-testid="code-lines" role="group" aria-label="The lines that it is about" tabIndex={0}>
      {lines.map(({ kind, old, new: now, text }, i) => (
        <div key={i} className="code-line" data-kind={kind}>
          <span className="code-number">{now ?? old}</span><span className="code-sign" title={WORDS[kind]}>{SIGN[kind]}</span><code>{shown(text)}</code>
        </div>
      ))}
    </div>
  );
}
