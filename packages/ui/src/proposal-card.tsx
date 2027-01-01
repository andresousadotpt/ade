import type { CodeAccount, CodeComment, ProposalRow } from "@ade/client";
import { useEffect, useRef, useState, useSyncExternalStore, type FormEvent, type MouseEvent } from "react";
import { hostName } from "./account-words.ts";
import { asWhom } from "./issue-detail.tsx";
import { client, entry } from "./core.ts";
import { HiddenNote, KeyNote, sendProblem } from "./comment-form.tsx";
import { itemName } from "./issue-lists.ts";
import { shown } from "./page.tsx";
import { useAgentName } from "./use-card.ts";
import { useClickGuard } from "./use-click-guard.ts";

/** The agent wrote something for GitHub or GitLab. Only the user sends it, after changing what they like. */
export function ProposalCard({ sessionId, row }: { sessionId: string; row: ProposalRow }) {
  return row.what === "request" ? <Request sessionId={sessionId} row={row} /> : <Reply sessionId={sessionId} row={row} />;
}

function useDecline(sessionId: string, row: ProposalRow, setProblem: (words: string) => void) {
  const ready = useSyncExternalStore(client.subscribeRequests, () => client.canAnswer(sessionId) && client.picked(sessionId, row.id) === undefined);
  const decline = () => void client.answerProposal(sessionId, row.id, "declined").then((answer) => { if (!answer.ok) setProblem(answer.message); });
  return { ready, decline };
}

function Request({ sessionId, row }: { sessionId: string; row: ProposalRow }) {
  const agent = useAgentName(sessionId);
  const [problem, setProblem] = useState("");
  const { ready, decline } = useDecline(sessionId, row, setProblem);
  const card = useRef<HTMLElement>(null);
  const counts = useClickGuard(card, ".question-actions button", row.id);
  const guarded = (action: () => void) => (event: MouseEvent) => { if (ready && counts(event.nativeEvent)) action(); };
  return (
    <section ref={card} className="question-card value-card" data-testid="proposal-card" data-row-id={row.id} aria-label={`${agent} proposes a pull request`}>
      <div className="question-body">
        <h2>{agent} proposes a pull request</h2>
        <p className="question-message">{shown(row.title)}</p>
        {row.text !== "" && <pre className="ask-detail code-order">{shown(row.text)}</pre>}
        <p className="form-note">Nothing is pushed or sent yet. You see all of it first, and can change the words.</p>
        <p className="form-note error" role="alert">{problem}</p>
      </div>
      <div className="question-actions to-end">
        <button type="button" className="refuse" data-testid="proposal-decline" disabled={!ready} onClick={guarded(decline)}>Don't create it</button>
        <button type="button" className="primary" data-testid="proposal-open" disabled={!ready} onClick={guarded(() => entry.openRequest?.({ sessionId, proposal: row.id }))}>Look at it</button>
      </div>
    </section>
  );
}

type Target = { accounts: CodeAccount[]; /** The comment as it is now. Undefined: it is gone, or the answer is for the item itself. */ comment: CodeComment | undefined };
/** An item can have thousands of comments. */
const PAGES = 10;

async function find(row: ProposalRow): Promise<Target> {
  const item = row.item!;
  const accounts = (await client.home.codeAccounts()).filter(({ kind, address, state }) => kind === item.app && address === item.address && state === "ok");
  if (row.commentId === null) return { accounts, comment: undefined };
  // Another account of the same app may not see the project.
  for (const account of accounts) {
    let next: string | null = null;
    try {
      for (let page = 0; page < PAGES && (page === 0 || next !== null); page++) {
        const answer: { comments: CodeComment[]; next: string | null } = await client.home.codeComments(account.id, item, next);
        const comment = answer.comments.find(({ id }) => id === row.commentId);
        if (comment) return { accounts: [account, ...accounts.filter((one) => one !== account)], comment };
        next = answer.next;
      }
    } catch { /* The next account. */ }
  }
  return { accounts, comment: undefined };
}

function Reply({ sessionId, row }: { sessionId: string; row: ProposalRow }) {
  const agent = useAgentName(sessionId);
  const item = row.item!;
  const [problem, setProblem] = useState("");
  const [target, setTarget] = useState<Target>();
  const [text, setText] = useState(row.text);
  const [busy, setBusy] = useState(false);
  const { ready, decline } = useDecline(sessionId, row, setProblem);
  const card = useRef<HTMLFormElement>(null);
  // Who it goes to can come late, and is something new to decide on.
  const counts = useClickGuard(card, ".question-actions button", `${row.id} ${target !== undefined}`);
  const [account] = target?.accounts ?? [];
  useEffect(() => {
    let here = true;
    find(row).then((target) => here && setTarget(target), (error: unknown) => here && setProblem(sendProblem(error, item.app)));
    return () => void (here = false);
  }, [row.id]);
  const lost = target !== undefined && row.commentId !== null && target.comment === undefined;
  const off = !ready || busy || account === undefined || text.trim() === "";
  const send = async () => {
    setBusy(true);
    setProblem("");
    try {
      const { project, kind, number } = item;
      const thread = target?.comment?.thread ?? null;
      await client.home.writeComment(account!.id, { project, kind, number, thread, text: text.trim() });
    } catch (error) {
      setProblem(sendProblem(error, item.app));
      return setBusy(false);
    }
    const answer = await client.answerProposal(sessionId, row.id, "sent");
    if (!answer.ok) setProblem(`It was sent. ${answer.message}`);
  };
  const submit = (event: FormEvent) => event.preventDefault();
  return (
    <form ref={card} className="question-card value-card" data-testid="proposal-card" data-row-id={row.id} aria-label={`${agent} proposes an answer`} onSubmit={submit}>
      <div className="question-body">
        <h2>{agent} wrote an answer for <span className="code-order">{shown(itemName(item))}</span></h2>
        {target?.comment && <blockquote className="proposal-to"><p>{shown(target.comment.author.login)} wrote</p>{shown(target.comment.text.replace(/\r\n?/g, "\n").trim())}</blockquote>}
        {lost && <p className="form-note warning">ADE doesn't find the comment any more. This would be a new comment, and no answer.</p>}
        <textarea className="question-text" data-testid="proposal-text" aria-label="Answer" rows={3} maxLength={60_000} defaultValue={row.text} readOnly={busy} onInput={(event) => setText(event.currentTarget.value)} />
        <KeyNote text={text} app={item.app} />
        <HiddenNote text={text} />
        {target && !account && <p className="form-note warning">You have no account at {hostName(item.app)} that can send it.</p>}
        <p className="form-note error" role="alert" data-testid="proposal-problem">{problem}</p>
      </div>
      <div className="question-actions to-end">
        <button type="button" className="refuse" data-testid="proposal-decline" disabled={!ready || busy} onClick={(event) => { if (counts(event.nativeEvent)) decline(); }}>Don't send it</button>
        <button type="button" className="primary" data-testid="proposal-send" disabled={off} onClick={(event) => { if (!off && counts(event.nativeEvent)) void send(); }}>{busy ? "Sending" : account ? `Send to ${asWhom(account)}` : "Send"}</button>
      </div>
    </form>
  );
}
