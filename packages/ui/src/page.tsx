import type { KeyboardEvent, ReactNode } from "react";
import { showHidden } from "./hidden-characters.ts";
import "./settings.css";

// What the pages of Settings and of Servers are made of.

export const shown = (text: string): string => showHidden(text).text;
/** An error can hold what a server said. */
export const words = (error: unknown): string => (error instanceof TypeError ? "The server did not answer" : shown((error as Error).message));

/** One setting. The search finds its name and its description, and shows the same row. */
export type Row = {
  id: string;
  name: string;
  about: string;
  icon: ReactNode;
  state?: { words: string; tone: "allowed" | "info" | "needs_you" | "error" | "running" };
  control?: ReactNode;
  /** What else the search finds it by. */
  words?: string;
  /** Only the search shows it, because the page has more than rows. */
  found?: true;
  testId?: string;
  dataName?: string;
  version?: string | undefined;
};
export type Section = { title: string; rows: Row[]; note?: ReactNode };

/** The arrow keys go through these, one after the other. */
export function moveFocus(event: KeyboardEvent, stops: HTMLElement[]): void {
  const step = { ArrowDown: 1, ArrowUp: -1 }[event.key];
  if (step === undefined || event.nativeEvent.isComposing) return;
  event.preventDefault();
  stops[stops.indexOf(document.activeElement as HTMLElement) + step]?.focus();
}

export function PageView({ name, about, live = false, back, action, testId, children }: { /** Above the name. */ back?: ReactNode; name: string; about: string; live?: boolean; action?: ReactNode; testId?: string; children: ReactNode }) {
  return (
    <section className="settings-page" data-testid="settings-page" aria-label={name}>
      <div data-testid={testId}>
        {back}
        <header>
          <div>
            <h1>{name}</h1>
            <p role={live ? "status" : undefined}>{about}</p>
          </div>
          {action}
        </header>
        {children}
      </div>
    </section>
  );
}

export function SectionView({ section: { title, rows, note } }: { section: Section }) {
  if (rows.length === 0 && !note) return null;
  return (
    <section>
      {title && <h2>{title}</h2>}
      {rows.length > 0 && <ul className="settings-rows">{rows.map((row) => <RowView key={row.id} row={row} />)}</ul>}
      {note}
    </section>
  );
}

export function RowView({ row: { id, name, version, about, icon, state, control, testId = "setting", dataName } }: { row: Row }) {
  return (
    <li className="setting" data-testid={testId} data-setting={id} data-name={dataName}>
      <span className={`setting-icon ${state?.tone === "info" ? "" : (state?.tone ?? "")}`}>{icon}</span>
      <div>
        <p className="code-order">{shown(name)}{version && <> <code>{shown(version)}</code></>}</p>
        {about && <p className="setting-about code-order">{shown(about)}</p>}
      </div>
      {state && <span className={`status ${state.tone}`}><span>{state.words}</span></span>}
      {control}
    </li>
  );
}
