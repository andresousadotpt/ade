import { MoreCommits, type CodeAccount, type CodeItem, type Push } from "@ade/client";
import { useEffect, useRef, useState, type FormEvent, type ReactNode } from "react";
import { accountName, hostName } from "./account-words.ts";
import { AppIcon } from "./app-icon.tsx";
import { openMarket } from "./app.ts";
import { useSession } from "./chat-header.tsx";
import { HiddenNote, KeyNote, sendProblem } from "./comment-form.tsx";
import { client, useServer } from "./core.ts";
import { Dialog } from "./dialog.tsx";
import { Icon } from "./icons.tsx";
import { asWhom, OpenThere } from "./issue-detail.tsx";
import { branchName, closes, numberName, openIn, projectAt, refKey, refOf, requestName } from "./issue-lists.ts";
import { addListed } from "./issue-store.ts";
import { Menu } from "./menu.tsx";
import { shown, words } from "./page.tsx";
import { serverName } from "./server-words.ts";
import "./market.css";
import "./issues.css";

// From the branch of a session to a pull request or a merge request. See docs/issues.md.

/** An account that knows the project, with the name of the project there. */
type Way = { account: CodeAccount; project: string; main: string | null };
type Found = {
  push: Push;
  ways: Way[];
  /** The request that this session has already, and that is open. */
  open: { item: CodeItem; into: string; from: string } | undefined;
};

/** Looks at the branch, at the accounts that know its project, and at the request that is there already. */
async function look(sessionId: string): Promise<Found> {
  const [push, accounts] = await Promise.all([client.pushable(sessionId), client.home.codeAccounts()]);
  const good = accounts.filter(({ state }) => state === "ok").map((account) => ({ account, project: push.place === null ? undefined : projectAt(push.place, account) }));
  const asked = good.filter((one): one is { account: CodeAccount; project: string } => one.project !== undefined).map(async ({ account, project }): Promise<Way | undefined> => {
    const found = await client.home.codeProject(account.id, project).catch(() => undefined);
    return found && { account, project: found.path, main: found.branch };
  });
  const ways = (await Promise.all(asked)).filter((way) => way !== undefined);
  const items = client.sessions().find(({ id }) => id === sessionId)?.items ?? [];
  let open: Found["open"];
  for (const item of items.filter(({ kind }) => kind === "change").reverse()) {
    const way = ways.find(({ account, project }) => refKey({ ...item, address: account.address, project }) === refKey(item));
    const detail = way && (await client.home.codeItem(way.account.id, item).catch(() => undefined));
    if (detail?.state === "open" && detail.change && !detail.change.fork) {
      open = { item: detail, into: detail.change.to, from: detail.change.from };
      break;
    }
  }
  return { push, ways, open };
}

export default function RequestDialog({ sessionId, proposal, close }: { sessionId: string; proposal?: string; close: () => void }) {
  const session = useSession(sessionId);
  const [found, setFound] = useState<Found>();
  const [problem, setProblem] = useState("");
  useEffect(() => {
    let here = true;
    look(sessionId).then((found) => here && setFound(found), (error: unknown) => here && setProblem(words(error)));
    return () => void (here = false);
  }, []);
  const title = found?.open ? `Push to ${numberName({ ...found.open.item, app: found.ways[0]!.account.kind })}` : `Create a ${found?.ways[0] ? requestName(found.ways[0].account.kind) : "pull request"}`;
  return (
    <Dialog name="request" title={title} about={session ? shown(session.title) : ""} close={close}>
      {problem ? <p className="form-note error" role="alert">{problem}</p> : !found ? <p className="form-note">Looking at the branch</p>
        : <Form sessionId={sessionId} found={found} proposal={proposal} close={close} />}
    </Dialog>
  );
}

function Form({ sessionId, found: { push, ways, open }, proposal, close }: { sessionId: string; found: Found; proposal: string | undefined; close: () => void }) {
  const session = useSession(sessionId);
  const server = useServer(sessionId);
  const card = client.card(sessionId);
  const written = card?.type === "proposal" && card.id === proposal && card.what === "request" ? card : undefined;
  const [way, setWay] = useState(ways[0]);
  const into = useRef<HTMLInputElement>(null);
  const [fields, setFields] = useState(() => {
    const to = open?.into ?? ways[0]?.main ?? push.main ?? "main";
    const title = written?.title ?? (push.commits.length === 1 ? push.commits[0]!.title : (session?.title ?? ""));
    const issue = session?.items?.findLast((item) => item.kind === "issue" && ways.some(({ account, project }) => refKey({ ...item, address: account.address, project }) === refKey(item)));
    const ends = issue && !written?.text.includes(closes(issue)) ? closes(issue) : "";
    const main = new Set([to, ways[0]?.main, push.main]);
    const branch = open?.from ?? (push.branch !== null && !main.has(push.branch) ? push.branch : branchName(title));
    return { to, title, text: [written?.text ?? "", ends].filter(Boolean).join("\n\n"), branch, draft: false };
  });
  const change = (part: Partial<typeof fields>) => setFields((old) => ({ ...old, ...part }));
  /** What was pushed already, so that a second try only makes the request. */
  const [pushed, setPushed] = useState<string>();
  const [step, setStep] = useState<"push" | "create">();
  const [problem, setProblem] = useState("");
  const [done, setDone] = useState<{ url: string; name: string } | "pushed">();
  const key = `${fields.branch} ${push.commit}`;
  /** What goes along, as the server there says it, when that is more than this computer knew. */
  const [going, setGoing] = useState<Pick<Push, "commits" | "more"> & { isNew?: boolean }>(push);
  const canPush = push.problem === null && push.commit !== null && push.url !== null;
  const makes = open === undefined && way !== undefined;
  const ready = canPush && step === undefined && fields.branch.trim() !== "" && (!makes || (fields.title.trim() !== "" && fields.to.trim() !== ""));
  const app = way?.account.kind ?? "github";

  const go = async () => {
    const [branch, to] = [fields.branch.trim(), fields.to.trim()];
    if (pushed !== key) {
      setStep("push");
      await client.pushBranch(sessionId, { commit: push.commit!, branch, into: to, url: push.url!, seen: going.commits.map(({ id }) => id), more: going.more }).catch((error: unknown) => {
        if (error instanceof MoreCommits) setGoing({ commits: error.commits, more: error.more, isNew: true });
        throw new Error(`Nothing was sent. ${words(error)}`);
      });
      setPushed(key);
    }
    if (!makes) return setDone(open ? { url: open.item.url, name: numberName({ ...open.item, app }) } : "pushed");
    setStep("create");
    const { account, project } = way;
    const item = await client.home.createChange(account.id, { project, from: branch, to, title: fields.title.trim(), text: fields.text.trim(), draft: fields.draft })
      .catch((error: unknown) => { throw new Error(`The branch is there now. ${sendProblem(error, account.kind)}`); });
    setDone({ url: item.url, name: numberName({ ...item, app: account.kind }) });
    addListed(item, account);
    // It is there. What follows is only for the lists and the card.
    await client.addItem(sessionId, refOf({ ...item, app: account.kind, address: account.address })).catch(() => undefined);
    if (written) await client.answerProposal(sessionId, written.id, "sent", item.url);
  };
  const submit = (event: FormEvent) => {
    event.preventDefault();
    if (!ready) return;
    setProblem("");
    go().catch((error: Error) => setProblem(error.message)).finally(() => setStep(undefined));
  };

  if (done) {
    return (
      <>
        <p className="status with-icon allowed" role="status" data-testid="request-done"><Icon name="check" />{done === "pushed" ? "The branch is pushed" : open ? `The commits are in ${done.name} now` : `${done.name} is there`}</p>
        <div className="dialog-actions">
          {done !== "pushed" && <OpenThere url={done.url} testId="request-open" className="quiet-button with-icon apart">{openIn(app)}</OpenThere>}
          <button type="button" className="primary" data-testid="request-close" onClick={close}>Close</button>
        </div>
      </>
    );
  }
  const exposed = session?.exposed;
  return (
    <form className="variable-form request-form" data-testid="request-form" onSubmit={submit}>
      {push.problem !== null && <p className="form-note error" role="alert" data-testid="request-problem">{shown(push.problem)}</p>}
      {push.place !== null && (
        <ul className="facts">
          <li><Icon name="branch" /><span>To <span className="code-order" data-testid="request-place">{shown(push.place)}</span>, with the Git sign-in of {serverName(server)}</span></li>
          {open && <li><Icon name="link" /><span>Into the branch <strong className="code-order" data-testid="request-into-branch">{shown(open.from)}</strong> of {numberName({ ...open.item, app })}</span></li>}
          {way && !open && <li><AppIcon app={app} /><span>The request is made by <strong className="code-order">{shown(accountName(way.account))}</strong> at {hostName(app)}</span>{ways.length > 1 && <Accounts ways={ways} way={way} pick={(way) => { setWay(way); if (way.main && into.current) { into.current.value = way.main; change({ to: way.main }); } }} />}</li>}
        </ul>
      )}
      <Commits {...going} />
      {push.dirty && <p className="form-note warning" data-testid="request-dirty">This session has changes that are not committed. They stay here.</p>}
      {exposed && <p className="form-note warning" data-testid="request-exposed">{exposed.files.length + exposed.more === 1 ? "A changed file has" : "Changed files have"} the value of a secret in {exposed.files.length + exposed.more === 1 ? "it" : "them"}. Take it out before you push.</p>}
      {canPush && !open && (
        <div className="request-branches">
          <label>Branch<input type="text" className="value-field" data-testid="request-branch" defaultValue={fields.branch} maxLength={200} spellCheck={false} readOnly={step !== undefined} onInput={(event) => change({ branch: event.currentTarget.value })} /></label>
          {makes && <label>Into<input ref={into} type="text" className="value-field" data-testid="request-into" defaultValue={fields.to} maxLength={200} spellCheck={false} readOnly={step !== undefined} onInput={(event) => change({ to: event.currentTarget.value })} /></label>}
        </div>
      )}
      {canPush && makes && (
        <>
          <label>Title<input type="text" className="value-field" data-testid="request-title-field" defaultValue={fields.title} maxLength={255} readOnly={step !== undefined} onInput={(event) => change({ title: event.currentTarget.value })} /></label>
          <label>Text<textarea className="request-text" data-testid="request-text" rows={5} maxLength={60_000} defaultValue={fields.text} readOnly={step !== undefined} onInput={(event) => change({ text: event.currentTarget.value })} /></label>
          <KeyNote text={`${fields.title}\n${fields.text}`} app={app} />
          <HiddenNote text={`${fields.title}\n${fields.text}`} />
          <label className="request-draft"><input type="checkbox" data-testid="request-draft" checked={fields.draft} disabled={step !== undefined} onChange={(event) => change({ draft: event.currentTarget.checked })} />It is a draft</label>
        </>
      )}
      {canPush && !way && (
        <p className="form-note" data-testid="request-no-account">No account of yours sees {shown(push.place ?? "this project")}, so ADE can push the branch and not make the request. <button type="button" className="text-button" onClick={() => { close(); openMarket("apps"); }}>Connect one</button></p>
      )}
      <p className="form-note error" role="alert" data-testid="request-error">{problem}</p>
      <div className="dialog-actions">
        <button type="button" className="refuse" disabled={step !== undefined} onClick={close}>Cancel</button>
        {canPush && <button type="submit" className="primary" data-testid="request-send" disabled={!ready}>{step === "push" ? "Pushing" : step === "create" ? "Creating" : label()}</button>}
      </div>
    </form>
  );

  function label(): ReactNode {
    if (!makes) return "Push";
    return pushed === key ? "Try again" : `Push and create the ${requestName(app)}`;
  }
}

function Commits({ commits, more, isNew = false }: { commits: Push["commits"]; more: number; isNew?: boolean }) {
  if (commits.length === 0) return <p className="form-note" data-testid="request-commits">There is no new commit, as far as this computer knows.</p>;
  const count = commits.length + more;
  return (
    <section className="request-commits" data-testid="request-commits" aria-label="Commits">
      {isNew && <p className="form-note warning" data-testid="request-more">These are all commits that aren't there yet. It was not clear before.</p>}
      <h3>{count === 1 ? "1 commit" : `${count} commits`}</h3>
      <ul tabIndex={commits.length > 5 ? 0 : undefined} aria-label={commits.length > 5 ? "All commits" : undefined}>
        {commits.map(({ id, title }) => <li key={id}><code>{id.slice(0, 7)}</code><span className="cut code-order">{shown(title)}</span></li>)}
        {more > 0 && <li>{more} more</li>}
      </ul>
    </section>
  );
}

function Accounts({ ways, way, pick }: { ways: Way[]; way: Way; pick: (way: Way) => void }) {
  return (
    <Menu testId="request-account" className="secondary" button="Change">
      {(close) => (
        <div role="menu" aria-label="Account" className="menu-items">
          {ways.map((one) => (
            <button key={one.account.id} type="button" role="menuitemradio" aria-checked={one === way} data-testid="request-account-choice" onClick={() => { pick(one); close(); }}>
              <AppIcon app={one.account.kind} /><span>{asWhom(one.account)}</span>{one === way && <Icon name="check" />}
            </button>
          ))}
        </div>
      )}
    </Menu>
  );
}
