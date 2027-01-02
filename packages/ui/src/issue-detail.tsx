import type { CodeAccount, CodeChange, CodeCheck, CodeComment, CodePerson } from "@ade/client";
import { useEffect, useState, useSyncExternalStore, type ReactNode } from "react";
import { accountName, hostName } from "./account-words.ts";
import { AppIcon } from "./app-icon.tsx";
import { CodeLines } from "./code-lines.tsx";
import { CommentForm } from "./comment-form.tsx";
import { getNow, subscribeNow } from "./clock.ts";
import { Icon, type IconName } from "./icons.tsx";
import { agoWords, itemName, lastPart, openIn, sizeWords, tookWords, type Item, type View } from "./issue-lists.ts";
import { addComment, AGAIN, getIssues, loadItem, openedOf, reloadItem } from "./issue-store.ts";
import { IssueTask } from "./issue-task.tsx";
import { shown } from "./page.tsx";

/** Text that someone wrote, as it was written: what a page would hide is here, too. */
const Said = ({ text }: { text: string }) => <div className="issue-text">{shown(text.replace(/\r\n?/g, "\n").trim())}</div>;
const MEMBER: Record<CodePerson["trust"], string> = { inside: "project member", outside: "not a project member", unknown: "maybe not a project member" };
const WHO: Record<CodePerson["trust"], string> = { inside: "who is a project member", outside: "who isn't a project member", unknown: "who is maybe not a project member" };

/** A page of GitHub or GitLab, in the browser of the user. */
export function OpenThere({ url, testId, children, className = "quiet-button with-icon" }: { url: string; testId: string; children: ReactNode; className?: string }) {
  const [failed, setFailed] = useState(false);
  const open = () => {
    setFailed(false);
    window.ade!.openLink(URL.parse(url)?.href ?? url).then((opened) => setFailed(!opened), () => setFailed(true));
  };
  return <button type="button" className={className} data-testid={testId} data-address={url} onClick={open}><Icon name="outside" />{failed ? "The page could not be opened" : children}</button>;
}

export function IssueDetail({ item, view, close }: { item: Item; view: View; close: () => void }) {
  const now = useSyncExternalStore(subscribeNow, getNow);
  const opened = openedOf(item);
  const account = getIssues().accounts?.find(({ id }) => id === item.account);
  /** What the user ticked by hand. The others follow who wrote them. */
  const [ticks, setTicks] = useState<ReadonlyMap<string, { on: boolean; text: string }>>(new Map());
  const [answering, setAnswering] = useState<string>();
  useEffect(() => {
    void loadItem(item);
    const timer = setInterval(() => { if (document.visibilityState === "visible") void loadItem(item, AGAIN - 1_000); }, AGAIN);
    return () => clearInterval(timer);
  }, []);

  const detail = opened?.detail;
  const isOwn = account !== undefined && account.login.toLowerCase() === item.author.login.toLowerCase();
  const state = [item.state !== "open" && (item.state === "merged" ? "Merged" : "Closed"), item.draft && "Draft"].filter(Boolean).map((words) => `${words}. `);
  const change = detail?.change;
  const comments = (opened?.comments ?? []).filter(({ text }) => text.trim() !== "");
  const talk = comments.filter(({ path }) => path === null);
  const review = threadsOf(comments.filter(({ path }) => path !== null));
  /** A tick is for the text that stood there. One that was changed since needs another one. */
  const ticked = ({ id, text }: CodeComment) => { const tick = ticks.get(id); return tick && tick.on && tick.text === text; };
  const isOn = (comment: CodeComment) => ticked(comment) ?? (comment.author.trust === "inside" && comment.resolved !== true);
  const tick = ({ id, text }: CodeComment, on: boolean) => setTicks((old) => new Map(old).set(id, { on, text }));
  const one = { now, isOn, tick, answer: account && account.state === "ok" ? setAnswering : undefined };
  const form = (thread: string | null) => account && (
    <CommentForm item={item} account={account} thread={thread} close={() => setAnswering(undefined)} sent={(comment) => { addComment(item, comment); setAnswering(undefined); void reloadItem(item); }} />
  );
  return (
    <section className="issue-detail" data-testid="issue-detail" aria-label={shown(item.title)}>
      <header className="panel-header">
        <button type="button" className="icon-button issue-back" aria-label="Back to the list" onClick={close}><Icon name="back" /></button>
        <AppIcon app={item.app} />
        <p className="code-order">{shown(itemName(item))}</p>
        <OpenThere url={item.url} testId="issue-open-there">{openIn(item.app)}</OpenThere>
      </header>
      <div className="issue-body" data-testid="issue-body">
        <h2>{shown(item.title)}</h2>
        {(!isOwn || !change) && (
          <p className="issue-who">
            {!change && state}
            {(item.createdAt ?? 0) > 0 ? `Opened ${agoWords(item.createdAt!, now)} by` : "By"} {shown(item.author.login)}{isOwn ? ", which is you" : detail && `, ${WHO[detail.author.trust]}`}
          </p>
        )}
        {change && <p className="issue-who">{state}<span className="code-order">{shown(change.from)}</span> into <span className="code-order">{shown(change.to)}</span>{change.fork && ", from another project"}{sizeWords(change) && `, ${sizeWords(change)}`}</p>}
        {opened?.problem && <p className="settings-note" role="alert">{opened.problem} <button type="button" className="quiet-button" onClick={() => void reloadItem(item)}>Try again</button></p>}
        {!detail && !opened?.problem && <p className="issue-who">Loading</p>}
        {detail && detail.text.trim() !== "" && <Said text={detail.text} />}
        {detail && detail.text.trim() === "" && <p className="issue-who">It has no text.</p>}
        {change && <Checks checks={opened!.checks} partly={opened!.partly} app={item.app} />}
        {change && <Merge change={change} app={item.app} />}
        {talk.length > 0 && (
          <section className="issue-part" aria-label="Comments">
            {change && <h3>Comments</h3>}
            {talk.map((comment) => <div key={comment.id}><Comment comment={comment} {...one} />{answering === comment.id && form(comment.thread)}</div>)}
          </section>
        )}
        {review.length > 0 && (
          <section className="issue-part" aria-label="Review">
            <h3>Review</h3>
            {review.map((thread) => (
              <div key={thread[0]!.id} className="issue-thread" data-resolved={thread[0]!.resolved === true || undefined}>
                {(thread[0]!.code?.length ?? 0) > 0 && <CodeLines lines={thread[0]!.code!} />}
                {thread.map((comment) => <div key={comment.id}><Comment comment={comment} {...one} />{answering === comment.id && form(comment.thread)}</div>)}
              </div>
            ))}
          </section>
        )}
        {opened?.more && <p className="issue-who">There are more comments in {hostName(item.app)}.</p>}
        {detail && account && (
          <section className="issue-part">
            {answering === "" ? form(null) : <button type="button" className="quiet-button with-icon issue-comment" data-testid="issue-comment" onClick={() => setAnswering("")}><Icon name="comment" />Write a comment</button>}
          </section>
        )}
      </div>
      {detail && opened && <IssueTask item={item} view={view} detail={detail} comments={comments.filter(isOn)} left={comments.filter((comment) => !isOn(comment)).length} checks={opened.checks} open={review.filter(([first]) => first!.resolved !== true).length} />}
    </section>
  );
}

/** The comments on one line belong together. */
function threadsOf(comments: readonly CodeComment[]): CodeComment[][] {
  const threads = new Map<string, CodeComment[]>();
  for (const comment of comments) threads.set(comment.thread, [...(threads.get(comment.thread) ?? []), comment]);
  return [...threads.values()];
}

function Comment({ comment, now, isOn, tick, answer }: { comment: CodeComment; now: number; isOn: (comment: CodeComment) => boolean; tick: (comment: CodeComment, on: boolean) => void; answer: ((id: string) => void) | undefined }) {
  const { id, author, text, at } = comment;
  return (
    <article className="issue-said" data-testid="issue-said" data-id={id}>
      <header>
        <p>
          {shown(author.login)}, {MEMBER[author.trust]}{comment.path !== null && comment.thread === id && <>, on <span className="code-order">{shown(comment.path)}</span>{comment.line !== null && ` ${placeWords(comment)}`}</>}
          {at > 0 && `, ${agoWords(at, now)}`}{comment.thread === id && comment.resolved === true && ", resolved"}
        </p>
        {answer && <button type="button" className="quiet-button" data-testid="issue-answer" aria-label={`Answer ${shown(author.login)}`} onClick={() => answer(id)}>Answer</button>}
        <label title="The agent reads the comments with a tick"><input type="checkbox" data-testid="issue-tick" checked={isOn(comment)} onChange={(event) => tick(comment, event.currentTarget.checked)} />For the agent</label>
      </header>
      <Said text={text} />
    </article>
  );
}

/** "line 42". The lines above it are from when it was written, and it can be at another place by now. */
function placeWords({ line, code }: CodeComment): string {
  const last = code?.at(-1);
  const was = last && (last.new ?? last.old);
  return was !== undefined && was !== null && was !== line ? `line ${was}, now ${line}` : `line ${line}`;
}

const CHECKS: Record<CodeCheck["state"], { icon: IconName; tone: string; words: string }> = {
  failed: { icon: "alert", tone: "error", words: "Failed" }, warning: { icon: "alert", tone: "needs_you", words: "Warning" }, running: { icon: "running", tone: "running", words: "Running" },
  waiting: { icon: "clock", tone: "info", words: "Waiting" }, passed: { icon: "check", tone: "allowed", words: "Passed" }, skipped: { icon: "minus", tone: "info", words: "Skipped" },
};
const ORDER = Object.keys(CHECKS);
/** The others are one click away. */
const SHOWN = 8;

function Checks({ checks, partly, app }: { checks: CodeCheck[]; partly: boolean | undefined; app: Item["app"] }) {
  const [all, setAll] = useState(false);
  /** Two checks can have the same name. */
  const nameOf = ({ id, name, group }: CodeCheck) => (group !== null && checks.some((other) => other.id !== id && other.name === name) ? `${group}: ${name}` : name);
  const sorted = [...checks].sort((a, b) => ORDER.indexOf(a.state) - ORDER.indexOf(b.state));
  return (
    <section className="issue-part" aria-label="Checks">
      <h3>Checks</h3>
      <ul className="issue-checks">
        {(all ? sorted : sorted.slice(0, SHOWN)).map((check) => {
          const { id, group, state, url, says, file, took } = check;
          const words = [nameOf(check), says].filter(Boolean).join(": ");
          return (
            <li key={id} data-testid="issue-check" data-state={state}>
              <span className={`status with-icon ${CHECKS[state].tone}`} role="img" aria-label={CHECKS[state].words} title={CHECKS[state].words}><Icon name={CHECKS[state].icon} /></span>
              <span className="cut code-order" title={shown([group, words].filter(Boolean).join(": "))}>{shown(words)}</span>
              {file ? <small className="cut code-order" title={shown(file)}>{shown(lastPart(file))}</small> : <small>{state === "passed" && took != null ? tookWords(took) : CHECKS[state].words}</small>}
              {url !== null && <OpenThere url={url} testId="issue-check-open" className="icon-button">{""}</OpenThere>}
            </li>
          );
        })}
      </ul>
      {sorted.length > SHOWN && <button type="button" className="quiet-button" aria-expanded={all} onClick={() => setAll(!all)}>{all ? "Show less" : `${sorted.length - SHOWN} more`}</button>}
      {checks.length === 0 && partly === false && <p className="issue-who">It has none.</p>}
      {partly === undefined && <p className="issue-who">This account can't see them, or {hostName(app)} gave no answer.</p>}
      {partly && <p className="issue-who">Some are missing here: this account can't see all of them, or there are too many.</p>}
    </section>
  );
}

const MERGE = { ready: "", no: "", checking: "", conflicts: "It has conflicts with the branch that it goes into.", blocked: "It can't go in yet: something that the project asks for is missing." } as const;

function Merge({ change: { merge, approvals }, app }: { change: CodeChange; app: Item["app"] }) {
  const { by, wanted, changes } = approvals;
  const lines = [
    by.length > 0 && `Approved by ${by.map(shown).join(", ")}${wanted !== null && wanted > by.length ? `. ${wanted} are needed` : ""}.`,
    by.length === 0 && wanted !== null && wanted > 0 && `Nobody approved it yet. ${wanted === 1 ? "One is" : `${wanted} are`} needed.`,
    changes.length > 0 && `${changes.map(shown).join(", ")} asked for changes.`,
    MERGE[merge],
  ].filter(Boolean) as string[];
  if (lines.length === 0) return null;
  return <section className="issue-part" aria-label={`What ${hostName(app)} says`}>{lines.map((line) => <p key={line} className="issue-who">{line}</p>)}</section>;
}

/** "GitHub as octo-dev" */
export const asWhom = (account: CodeAccount): string => `${hostName(account.kind)} as ${shown(accountName(account))}`;
