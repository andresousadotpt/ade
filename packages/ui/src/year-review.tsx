import type { Count, Server, Year } from "@ade/client";
import { useEffect, useMemo, useRef, useState, type CSSProperties, type ReactNode } from "react";
import { Dialog } from "./dialog.tsx";
import { Icon } from "./icons.tsx";
import { shown } from "./page.tsx";
import { many } from "./schedule-words.ts";
import { badge } from "./session-list.ts";
import "./servers.css";
import { addYears, columnsOf, LEVELS, levelOf, monthColumns, NO_COLOR, squaresOf, storyOf, type WholeYear } from "./usage-words.ts";
import { awayNotes, type Answer } from "./use-usage.ts";
import { draw, LEVEL_COLORS } from "./year-picture.ts";

// A year in review, from the mockup 21. See docs/usage.md.

const MOST = 8;

export function YearReview({ year, servers, answers, colors, icon, now }: { year: number; servers: readonly Server[]; answers: ReadonlyMap<string, Answer<Year>>; colors: ReadonlyMap<string, string>; icon: (name: string) => ReactNode; now: number }) {
  const [saving, setSaving] = useState(false);
  const all = useMemo(() => addYears(servers.flatMap((server) => {
    const value = answers.get(server.key)?.value;
    return value ? [{ server: server.name, year: value }] : [];
  })), [servers, answers]);
  const notes = awayNotes(servers, answers, now);
  const loaded = [...answers.values()].some(({ value }) => value !== undefined);
  if (!loaded || all.sessions === 0) {
    return (
      <section className="usage-page" data-testid="usage-review" aria-label={`${year} in review`}>
        <header className="usage-head"><h1>{year} in review</h1></header>
        <p className="note" data-testid="usage-none">{loaded ? ["No agent worked in this year.", ...notes].join(" ") : notes.join(" ") || "Loading"}</p>
      </section>
    );
  }
  const story = storyOf(all, year, now);
  const squares = squaresOf(all, year, now);
  const day = (day: number) => new Date(year, 0, day + 1).toLocaleDateString("en-GB", { weekday: "long", day: "numeric", month: "long" });
  return (
    <section className="usage-page" data-testid="usage-review" aria-label={`${year} in review`}>
      <header className="usage-head">
        <h1>{year} in review</h1>
        <button type="button" className="secondary with-icon" data-testid="year-save" onClick={() => setSaving(true)}><Icon name="save" />Save as image</button>
      </header>
      <h2 className="year-title" data-testid="year-title">{story.title}</h2>
      <p className="year-about" data-testid="year-about">{story.about}</p>
      <div className="year-days" style={{ gridTemplateColumns: `repeat(${columnsOf(squares)}, minmax(0, 1fr))` }} role="img" aria-label={`${story.title}. ${story.facts.map(([name, value]) => `${name}: ${value}`).join(". ")}`}>
        {squares.map(({ day: number, row, column, sessions, unknown }) => (
          <i key={number} data-testid={sessions > 0 ? "year-day" : undefined} title={unknown ? undefined : `${day(number)}: ${sessions === 0 ? "no session" : many(sessions, "session")}`} style={{ gridRow: row + 1, gridColumn: column + 1, background: unknown ? undefined : LEVEL_COLORS[levelOf(sessions)] }} />
        ))}
        {monthColumns(year, squares).map(({ words, column }) => <span key={words} style={{ gridColumn: `${column + 1} / span 4` }}>{words}</span>)}
      </div>
      <ul className="year-levels" aria-label="Sessions in a day">
        <li>Sessions in a day</li>
        {LEVELS.map(({ words }, i) => <li key={words}><i style={{ background: LEVEL_COLORS[i] }} />{words}</li>)}
      </ul>
      <dl className="year-facts">{story.facts.map(([name, value]) => <div key={name}><dt>{name}</dt><dd data-testid="year-fact" data-name={name}>{value}</dd></div>)}</dl>
      <div className="year-lists">
        <Bars title="Agents" counts={all.agents} color={(name) => colors.get(name)} sign={icon} />
        <Bars title="Projects" counts={all.projects} sign={(name) => { const { letters, colour } = badge(name); return <span className={`badge colour-${colour}`} aria-hidden>{letters}</span>; }} />
        <Bars title="Servers" counts={all.servers} sign={(name) => <Icon name={servers.some((server) => server.key === "" && server.name === name) ? "laptop" : "server"} />} />
      </div>
      <p className="usage-note">{[...(all.since !== null && all.since > new Date(year, 0, 2).getTime() ? [`Counted since ${new Date(all.since).toLocaleDateString("en-GB", { day: "numeric", month: "long" })}.`] : []), ...notes, "Built from the records on your own computers. Nothing is uploaded."].join(" ")}</p>
      {saving && <SaveDialog all={all} year={year} now={now} colors={colors} close={() => setSaving(false)} />}
    </section>
  );
}

function Bars({ title, counts, color, sign }: { title: string; counts: readonly Count[]; color?: (name: string) => string | undefined; sign: (name: string) => ReactNode }) {
  const most = counts[0]?.sessions ?? 1;
  return (
    <section data-testid="year-list" data-name={title}>
      <h3>{title}</h3>
      <ul>
        {counts.slice(0, MOST).map(({ name, sessions }) => (
          <li key={name}>
            {sign(name)}<span className="cut">{shown(name)}</span>
            <div className="year-bar"><i style={{ "--part": sessions / most, background: color?.(name) ?? NO_COLOR } as CSSProperties} /><span>{sessions.toLocaleString("en")}</span></div>
          </li>
        ))}
      </ul>
      {counts.length > MOST && <p className="usage-note">And {counts.length - MOST} more</p>}
    </section>
  );
}

/** It shows the picture as it will be, so that nobody shares a name by accident. */
function SaveDialog({ all, year, now, colors, close }: { all: WholeYear; year: number; now: number; colors: ReadonlyMap<string, string>; close: () => void }) {
  const canvas = useRef<HTMLCanvasElement>(null);
  const [projects, setProjects] = useState(false);
  const [servers, setServers] = useState(false);
  const [problem, setProblem] = useState("");
  useEffect(() => draw(canvas.current!, { all, year, now, colors, projects, servers }), [all, year, now, colors, projects, servers]);
  const save = () => canvas.current!.toBlob((picture) => {
    if (!picture) return setProblem("ADE can't make this picture");
    const link = document.createElement("a");
    link.href = URL.createObjectURL(picture);
    link.download = `ADE ${year} in review.png`;
    link.click();
    setTimeout(() => URL.revokeObjectURL(link.href), 60_000);
    close();
  }, "image/png");
  const choice = (name: string, about: string, testId: string, on: boolean, set: (on: boolean) => void) => (
    <label className="year-choice"><span>{name}<small>{about}</small></span><input type="checkbox" role="switch" className="switch" data-testid={testId} checked={on} onChange={() => set(!on)} /></label>
  );
  return (
    <Dialog name="year-picture" wide title="Save as image" about="The picture stays on this computer. This is what it shows" close={close}>
      <canvas ref={canvas} className="year-preview" role="img" aria-label={`The picture of ${year}`} />
      {choice("Names of projects", "Without them, it says only how many", "year-projects", projects, setProjects)}
      {choice("Names of servers", "Without them, it says only how many", "year-servers", servers, setServers)}
      <p className="dialog-error" role="alert">{problem}</p>
      <div className="dialog-actions">
        <button type="button" className="refuse" onClick={close}>Cancel</button>
        <button type="button" className="primary" data-testid="year-download" onClick={save}>Save</button>
      </div>
    </Dialog>
  );
}
