import { LONGEST_LINE, type DiffLine, type FileSummary } from "./diff-lines.ts";
import { showHidden } from "./hidden-characters.ts";
import { counts } from "./session-list.ts";

// What the desktop and the phone show of a change.

/** "Renamed +3 −1". */
export function summary({ status, binary, added, removed }: FileSummary): string {
  const word = status === "deleted" ? "Deleted" : status === "renamed" ? "Renamed" : binary ? "Not text" : "";
  return [word, counts({ added, removed })].filter(Boolean).join(" ");
}

const SIGN: Partial<Record<DiffLine["kind"], string>> = { add: "+", del: "-" };

/** One line of a change. In the phone app it can wrap. */
export function Line({ line, file }: { line: DiffLine; file: FileSummary | undefined }) {
  if (line.kind === "file") {
    return (
      <div className="line file">
        <div>
          <span className="cut code-order">{showHidden(line.text).text}</span>
          {file && file.added > 0 && <span className="added">+{file.added}</span>}
          {file && file.removed > 0 && <span className="removed">-{file.removed}</span>}
        </div>
      </div>
    );
  }
  if (line.kind === "space") return <div className="line" />;
  if (line.kind === "hunk" || line.kind === "note") return <div className={`line ${line.kind}`}>{line.kind === "hunk" ? "⋯ " : ""}{showHidden(line.text).text}</div>;
  return (
    <div className={`line ${line.kind}`}>
      <span className="number">{line.after ?? line.before}</span>
      <span className="sign">{SIGN[line.kind]}</span>
      <span className="code-order">{codeText(line)}</span>
    </div>
  );
}

function codeText({ kind, text }: DiffLine): string {
  const cut = text.length > LONGEST_LINE ? `${text.slice(0, LONGEST_LINE)} … ${text.length - LONGEST_LINE} more characters` : text;
  // The end of a Windows line is news only where a line changed.
  return showHidden(cut.endsWith("\r") ? `${cut.slice(0, -1)}${kind === "same" ? "" : "␍"}` : cut).text;
}
