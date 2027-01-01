import { CodeError, type CodeAccount, type CodeComment, type CodeHostKind, type CodeRef } from "@ade/client";
import { useEffect, useRef, useState, type FormEvent } from "react";
import { hostName, problemWords } from "./account-words.ts";
import { client } from "./core.ts";
import { asWhom } from "./issue-detail.tsx";
import { showHidden } from "./hidden-characters.ts";
import { keysIn } from "./key-rules.ts";

/** What went wrong when something was sent there. */
export function sendProblem(error: unknown, app: CodeHostKind): string {
  const name = hostName(app);
  const code = error instanceof CodeError ? error.code : undefined;
  if (code === "no_rights") return `${name} doesn't let this account do that. A token that only reads can't send anything`;
  if (code === "refused") return `${name} didn't take it, and nothing was made`;
  if (code === "unsure") return `ADE sent it and got no answer. Look at ${name} before you send it again`;
  return problemWords(error, app);
}

/** A key that would be there for everybody. */
export const KeyNote = ({ text, app }: { text: string; app: CodeHostKind }) => {
  const count = keysIn([text]).length;
  return count === 0 ? null : <p className="form-note warning" data-testid="key-note">This seems to hold {count === 1 ? "a key" : `${count} keys`}. Everybody who can see the project on {hostName(app)} would see it.</p>;
};

/** The field shows nothing of them, and they could hold anything. */
export function HiddenNote({ text }: { text: string }) {
  const { count } = showHidden(text);
  return count === 0 ? null : <p className="form-note warning" data-testid="hidden-note">{count === 1 ? "1 character of this can't be seen" : `${count} characters of this can't be seen`}, and would go along. Write these places again, or don't send it.</p>;
}

/** The whole text that goes out stands above the button. Nothing is sent without it. */
export function CommentForm({ item, account, thread, close, sent }: { item: CodeRef; account: CodeAccount; thread: string | null; close: () => void; sent: (comment: CodeComment) => void }) {
  const [text, setText] = useState("");
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState("");
  const field = useRef<HTMLTextAreaElement>(null);
  useEffect(() => field.current!.focus(), []);
  const submit = async (event: FormEvent) => {
    event.preventDefault();
    if (busy || text.trim() === "") return;
    setBusy(true);
    setProblem("");
    try {
      const { project, kind, number } = item;
      sent(await client.home.writeComment(account.id, { project, kind, number, thread, text: text.trim() }));
    } catch (error) {
      setProblem(sendProblem(error, item.app));
      setBusy(false);
    }
  };
  return (
    <form className="comment-form" data-testid="comment-form" onSubmit={(event) => void submit(event)}>
      <textarea ref={field} data-testid="comment-text" aria-label={thread === null ? "Comment" : "Answer"} rows={3} maxLength={60_000} readOnly={busy} placeholder={thread === null ? "Write a comment" : "Write an answer"} onInput={(event) => setText(event.currentTarget.value)} />
      <KeyNote text={text} app={item.app} />
      <HiddenNote text={text} />
      <p className="form-note error" role="alert" data-testid="comment-problem">{problem}</p>
      <div className="dialog-actions">
        <button type="button" className="refuse" disabled={busy} onClick={close}>Cancel</button>
        <button type="submit" className="primary" data-testid="comment-send" disabled={busy || text.trim() === ""}>{busy ? "Sending" : `Send to ${asWhom(account)}`}</button>
      </div>
    </form>
  );
}
