import type { AppTool, MarketApp, Server, ToolApp, ToolApps, ToolRule, ToolVersion } from "@ade/client";
import { useState, type ReactNode } from "react";
import { createPortal } from "react-dom";
import { newSessionWith } from "./app.ts";
import { AppLogo } from "./app-logo.tsx";
import { AppHead, Back, Examples, Information, pagesOf, type From } from "./app-parts.tsx";
import { client } from "./core.ts";
import { Icon } from "./icons.tsx";
import { categoryName } from "./market-words.ts";
import { SectionView, shown, words, type Row } from "./page.tsx";
import { serverName } from "./server-words.ts";
import { AddToolDialog, RenameToolDialog, RenewToolDialog, ToolAccountDialog } from "./tool-dialogs.tsx";
import { commandText, needsUser, placeText, projectsText, toolAccountName, toolAccountState, toolAppState, toolsText, whereText, withNews } from "./tool-words.ts";
import { projectNames, whenWords } from "./variables.ts";

// The page of a connected app, from the mockup 03.

const RULES: [ToolRule, string][] = [["allow", "Allow"], ["ask", "Ask"], ["block", "Block"]];
type Open = { dialog: "add" | "rename" } | { dialog: "account" | "renew"; id: string };
type Of = { server: Server; /** There are others. */ several: boolean; app: ToolApp; /** What the marketplace says about it. */ entry: MarketApp | undefined; from: From; projects: ToolApps["projects"]; now: number; trouble: ReactNode; done: string; say: (said: string) => void };

export function ToolPage({ server, several, app, entry, from, projects, now, trouble, done, say }: Of) {
  const [open, setOpen] = useState<Open>();
  const away = server.state !== "ready";
  const close = () => setOpen(undefined);
  const finish = (said: string) => {
    say(said);
    close();
  };
  const show = (next: Open) => {
    say("");
    setOpen(next);
  };
  const names = projectNames(projects);
  const where = whereText(server);
  const rows = app.accounts.map((account): Row => {
    const { id, how, usedAt } = account;
    const name = toolAccountName(account, app.place);
    return {
      id, name, about: [`For ${projectsText(account.projects, names)}`, toolsText(account), usedAt === null ? "never used" : `used ${whenWords(usedAt, now)}`].join(", "),
      icon: <Icon name="person" />, state: toolAccountState(account), testId: "tool-account-row", dataName: account.name ?? "",
      control: (
        <>
          {needsUser(account) && how !== "none" && <button type="button" className="secondary" data-testid="tool-renew" disabled={away} aria-label={`Renew ${shown(name)}`} onClick={() => show({ dialog: "renew", id })}>Renew</button>}
          <button type="button" className="secondary" data-testid="tool-account-open" disabled={away} aria-label={`Details of ${shown(name)}`} onClick={() => show({ dialog: "account", id })}>Details</button>
        </>
      ),
    };
  });
  const chosen = open && "id" in open ? app.accounts.find(({ id }) => id === open.id) : undefined;
  const { place } = app;
  const pick = entry?.pick;
  return (
    <section className="settings-page" data-testid="tool-page" data-name={app.name} aria-label={shown(app.name)}>
      <div>
        <Back to={from} />
        <AppHead logo={<AppLogo name={app.name} app={entry} />} name={app.name} about={several ? `On ${where}, ${placeText(place)}` : placeText(place)} state={toolAppState(app)}>
          <button type="button" className="secondary" data-testid="tool-rename-open" disabled={away} onClick={() => show({ dialog: "rename" })}>Rename</button>
          <button type="button" className="primary with-icon" data-testid="tool-account-add" disabled={away} onClick={() => show({ dialog: "add" })}><Icon name="plus" />Add account</button>
        </AppHead>
            {away && <p className="settings-note" role="status">{serverName(server)} is away. This is what it said last, and nothing can be changed now.</p>}
            <SectionView section={{ title: "Accounts", rows, note: <>{trouble}<p className="settings-note" role="status" data-testid="tool-done">{done}</p></> }} />
            {pick && <Examples app={entry!} pick={pick} start={away ? undefined : (text) => newSessionWith(server.key, text)} />}
            <Rules server={server} app={app} away={away} />
        <Information facts={[
          pick != null && ["Developer", pick.developer],
          pick != null && ["Category", categoryName(pick.category)],
          several && ["Server", serverName(server)],
          "url" in place ? ["Address", shown(place.url)] : ["Command", <code>{shown(commandText(place.command, place.args))}</code>],
          ["It says that it is", shown(`${app.says || "Nothing"}${app.version ? ` ${app.version}` : ""}`)],
          ["Checked by", "Nobody. Only you decided that you trust it"],
          ["Sign-ins are kept", `Encrypted on ${where}. ADE gives them to no agent and to no other server`],
          ...(pick ? pagesOf(pick) : []),
        ]} />
      </div>
      {/* Not in the page, whose styles are for its own parts. */}
      {open && createPortal(
        open.dialog === "add" ? <AddToolDialog servers={[server]} to={{ server, app }} close={close} finish={(_server, _made, said) => finish(said)} />
          : open.dialog === "rename" ? <RenameToolDialog server={server} app={app} close={close} finish={finish} />
          : !chosen ? null
          : open.dialog === "renew" ? <RenewToolDialog key={chosen.id} server={server} app={app} account={chosen} close={close} finish={finish} />
          : <ToolAccountDialog key={chosen.id} server={server} app={app} account={chosen} projects={projects} close={close} finish={finish} renew={() => show({ dialog: "renew", id: chosen.id })} />,
        document.body,
      )}
    </section>
  );
}

function Rules({ server, app, away }: { server: Server; app: ToolApp; away: boolean }) {
  /** What was clicked, until the server says it itself. */
  const [clicked, setClicked] = useState<{ of: ToolApp; rules: ReadonlyMap<string, ToolRule> }>();
  const [problem, setProblem] = useState("");
  const rules = clicked?.of === app ? clicked.rules : undefined;
  const set = (tools: AppTool[], rule?: ToolRule) => {
    setProblem("");
    setClicked({ of: app, rules: new Map([...(rules ?? []), ...tools.map((tool) => [tool.name, rule ?? tool.rule] as const)]) });
    client.at(server.key).ruleTools(app.id, tools.map(({ name, versions, rule: now }) => ({ tool: name, rule: rule ?? now, prints: versions.map(({ print }) => print) }))).catch((error: unknown) => {
      setClicked(undefined);
      setProblem(words(error));
    });
  };
  const news = withNews(app).filter(({ name }) => !rules?.has(name));
  return (
    <section>
      <h2>What agents can do</h2>
      <p className="settings-note tool-note">These rules count for every agent, whatever its own settings say. That a tool only reads is what the app says about itself. Nobody checks it.</p>
      {news.length > 0 && (
        <p className="key-note" data-testid="tool-news"><Icon name="alert" /><span>{news.length === 1 ? "1 tool is new or changed. It asks" : `${news.length} tools are new or changed. They ask`} until you looked at {news.length === 1 ? "it" : "them"}.</span>
          <button type="button" className="quiet-button" data-testid="tool-seen-all" disabled={away} onClick={() => set(news)}>I looked at {news.length === 1 ? "it" : "all"}</button></p>
      )}
      {problem && <p className="dialog-error" role="alert" data-testid="tool-rules-problem">{shown(problem)}</p>}
      {app.tools.length === 0 ? <p className="settings-note">It has no tools.</p> : (
        <ul className="tool-rules">{app.tools.map((tool) => <ToolView key={tool.name} app={app} tool={tool} rule={rules?.get(tool.name) ?? tool.rule} isNews={tool.news !== null && !rules?.has(tool.name)} away={away} set={(rule) => set([tool], rule)} />)}</ul>
      )}
    </section>
  );
}

const whatOf = (name: string, { title, about }: ToolVersion): string => [title !== "" && title !== name ? title : "", about].filter(Boolean).join(". ");

function ToolView({ app, tool: { name, news, versions }, rule, isNews, away, set }: { app: ToolApp; tool: AppTool; rule: ToolRule; isNews: boolean; away: boolean; set: (rule: ToolRule) => void }) {
  const [open, setOpen] = useState(false);
  const what = whatOf(name, versions[0]!);
  const several = versions.length > 1;
  const namesOf = ({ accounts }: ToolVersion) => app.accounts.filter(({ id }) => accounts.includes(id)).map((account) => toolAccountName(account, app.place)).join(", ");
  return (
    <li data-testid="tool" data-name={name} data-rule={rule}>
      <div className="tool-head">
        <button type="button" className="tool-open" data-testid="tool-open" aria-expanded={open} onClick={() => setOpen(!open)}>
          <span><code>{shown(name)}</code>{isNews && <em>{news === "new" ? "New" : "Changed"}</em>}{several && <em data-testid="tool-versions">{versions.length} versions</em>}{versions.every(({ readsOnly }) => readsOnly) && <small>only reads</small>}</span>
          {!open && what !== "" && <small className="tool-about code-order">{shown(what)}</small>}
        </button>
        <div className="segments" role="radiogroup" aria-label={`Rule for ${shown(name)}`}>
          {RULES.map(([one, label]) => <label key={one}><input type="radio" name={`rule-${name}`} data-testid={`tool-${one}`} checked={rule === one} disabled={away} onChange={() => set(one)} />{label}</label>)}
        </div>
      </div>
      {open && several && <p className="form-note tool-note">The app says something else for some accounts. The rule counts for all of them.</p>}
      {open && versions.map((version) => (
        <div key={version.print} className="tool-more" data-testid="tool-more">
          {several && <h3 className="code-order">For {shown(namesOf(version))}</h3>}
          <p className="code-order">{shown(whatOf(name, version)) || "It says nothing about itself."}</p>
          {several && version.readsOnly && <p className="form-note">It says that it only reads.</p>}
          <p className="form-note">What it takes:</p>
          <pre className="code-order" tabIndex={0}>{shown(JSON.stringify(version.arguments, null, 2) ?? "")}</pre>
        </div>
      ))}
    </li>
  );
}
