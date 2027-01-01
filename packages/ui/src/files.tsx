import type { ChangedFile, FileContent, Image, Session } from "@ade/client";
import { useEffect, useId, useLayoutEffect, useMemo, useRef, useState, useSyncExternalStore, type KeyboardEvent } from "react";
import { closeFile, getScreen, openFile, subscribeScreen, type OpenFile } from "./app.ts";
import { size } from "./approval.ts";
import { useSession } from "./chat-header.tsx";
import { client, entry, useConnected } from "./core.ts";
import { LONGEST_LINE } from "./diff-lines.ts";
import { changeWords, fileLines, moveIn, shownFolders, splitPath, treeRows, type Listing, type TreeRow } from "./file-tree.ts";
import "./files.css";
import { showHidden } from "./hidden-characters.ts";
import { Icon } from "./icons.tsx";
import { aloneSize } from "./image-layout.ts";
import { LINE, useVisible } from "./lines.ts";
import { Picture } from "./picture.tsx";
import { pictureOf, retryPicture, subscribePictures } from "./pictures.ts";

const ROW = 32;
const PADDING = 8;
/** Wait for a pause in typing. */
const PAUSE = 120;

type Tab = "changed" | "all";
/** What each session had open here. In memory only. */
type Kept = { tab: Tab | undefined; open: ReadonlySet<string>; active: Record<string, string | undefined> };
const kept = new Map<string, Kept>();
/** How far down each file was. */
const places = new Map<string, number>();

const shown = (text: string) => showHidden(text).text;
const words = (error: unknown) => (error instanceof TypeError ? "The server did not answer" : (error as Error).message);

/** The files in the folder of a session, to read. Names and content are untrusted, so they are only ever text. */
export default function Files({ sessionId }: { sessionId: string }) {
  const session = useSession(sessionId);
  if (session?.folder) return <Panel session={session} />;
  return (
    <section className="files-panel" data-testid="files" aria-label="Files">
      <header className="panel-header"><h2>Files</h2></header>
      {session && <p className="note">This session has no folder.</p>}
    </section>
  );
}

function Panel({ session }: { session: Session }) {
  const { id, changes } = session;
  const before = kept.get(id);
  const connected = useConnected(id);
  const file = useSyncExternalStore(subscribeScreen, () => getScreen().files[id]);
  const path = file?.path;
  const [tab, setTab] = useState<Tab>(() => before?.tab ?? (changes && changes.files > 0 ? "changed" : "all"));
  const [open, setOpen] = useState<ReadonlySet<string>>(() => before?.open ?? new Set());
  const [active, setActive] = useState<Kept["active"]>(() => before?.active ?? {});
  const [query, setQuery] = useState<string>();
  const [attempt, setAttempt] = useState(0);
  useEffect(() => void kept.set(id, { tab, open, active }));

  // Another version means that something may be different on the disk.
  const version = `${changes?.rev} ${session.statusAt} ${connected} ${attempt}`;
  const searching = query !== undefined;
  const changed = useChanged(id, version, connected && (tab === "changed" || path !== undefined));
  const listings = useListings(id, version, open, connected && tab === "all" && !searching && path === undefined);
  const found = useFound(id, query);

  // What had the focus goes away when a file or the search opens or closes.
  const section = useRef<HTMLElement>(null);
  const view = `${path} ${searching}`;
  const drawn = useRef(view);
  useLayoutEffect(() => {
    if (drawn.current === view) return;
    drawn.current = view;
    section.current!.querySelector<HTMLElement>(path === undefined && searching ? "input" : "[data-main]")?.focus();
  }, [view]);

  const pick = (row: Row) => {
    if (row.kind === "file") return openFile(id, row.path);
    if (row.kind !== "folder") return;
    const next = new Set(open);
    if (!next.delete(row.path)) next.add(row.path);
    setOpen(next);
  };
  const list = searching ? "found" : tab;
  const rows = useMemo<Row[]>(
    () => (list === "all" ? treeRows(listings, open) : list === "changed" ? changedRows(changed) : foundRows(found)),
    [list, listings, open, changed, found],
  );
  const at = Math.max(0, rows.findIndex((row) => row.path === active[list]));
  const go = (to: number) => setActive({ ...active, [list]: rows[to]?.path });
  const listId = useId();
  const keyDown = (event: KeyboardEvent) => {
    if (event.nativeEvent.isComposing || event.metaKey || event.ctrlKey || event.altKey) return;
    const typing = event.currentTarget instanceof HTMLInputElement;
    if (event.key === "Enter" || (event.key === " " && !typing)) {
      event.preventDefault();
      if (rows[at]) pick(rows[at]);
      return;
    }
    // In the search field, these keys move in the text.
    if (typing && !["ArrowDown", "ArrowUp", "PageDown", "PageUp"].includes(event.key)) return;
    const move = moveIn(rows, at, event.key);
    if (!move) return;
    event.preventDefault();
    if ("to" in move) go(move.to);
    else pick(rows[at]!);
  };
  const escape = (event: KeyboardEvent) => {
    if (event.key !== "Escape" || event.nativeEvent.isComposing || (path === undefined && !searching)) return;
    event.preventDefault();
    if (!closeFile(id)) setQuery(undefined);
  };
  const problem = list === "changed" ? changed?.problem : list === "found" ? found?.problem : undefined;
  const more = list === "changed" ? changed?.more : 0;

  return (
    <section ref={section} className="files-panel" data-testid="files" aria-label="Files" onKeyDown={escape}>
      {file && path !== undefined ? (
        <>
          <header className="panel-header">
            <button type="button" className="icon-button" aria-label="Back to the list of files" title="Back" data-testid="file-back" onClick={() => closeFile(id)}><Icon name="back" /></button>
            <h2 className="code-order" title={shown(path)}>{shown(splitPath(path).name)}</h2>
            <p className="code-order">{shown(splitPath(path).folder)}</p>
          </header>
          <FileView key={path} sessionId={id} target={file} version={version} deleted={changed?.files.find((file) => file.path === path)?.status === "deleted"} retry={() => setAttempt(attempt + 1)} />
        </>
      ) : (
        <>
          <header className="panel-header">
            {searching ? (
              <>
                <Icon name="search" />
                <input
                  type="text" role="combobox" placeholder="Search files" aria-label="Search files" data-testid="files-search" spellCheck={false} autoComplete="off" defaultValue={query}
                  aria-controls={listId} aria-expanded={rows.length > 0} aria-activedescendant={rows.length > 0 ? `${listId}-${at}` : undefined}
                  onInput={(event) => setQuery(event.currentTarget.value)} onKeyDown={keyDown}
                />
                <button type="button" className="icon-button" aria-label="Close the search" title="Close" onClick={() => setQuery(undefined)}><Icon name="close" /></button>
              </>
            ) : (
              <>
                <div className="tabs">
                  <Tab name={changes && changes.files > 0 ? `Changed ${changes.files}` : "Changed"} on={tab === "changed"} click={() => setTab("changed")} />
                  <Tab name="All files" on={tab === "all"} click={() => setTab("all")} />
                </div>
                <button type="button" className="icon-button" aria-label="Search files" title="Search files" data-testid="files-search-open" onClick={() => setQuery("")}><Icon name="search" /></button>
              </>
            )}
          </header>
          {searching && <p className="only-read" role="status">{found?.paths && `${found.paths.length} found`}</p>}
          {problem ? <p className="note" data-main tabIndex={-1}>{problem} <button type="button" className="quiet-button" onClick={() => setAttempt(attempt + 1)}>Try again</button></p>
            : rows.length > 0 ? <List key={list} id={listId} tree={list === "all"} label={list === "all" ? "All files" : list === "changed" ? "Changed files" : "Files found"} rows={rows} at={at} go={go} pick={pick} keyDown={keyDown} />
            : <p className="note" data-main tabIndex={-1}>{emptyWords(list, query, changed, found)}</p>}
          {list === "changed" && !!more && <p className="files-note">{more} more {more === 1 ? "file is" : "files are"} not shown</p>}
          {list === "found" && found?.more && <p className="files-note">There are more. Type more to find them</p>}
        </>
      )}
    </section>
  );
}

function Tab({ name, on, click }: { name: string; on: boolean; click: () => void }) {
  return <span className="tab" data-on={on || undefined}><button type="button" aria-pressed={on} onClick={click}>{name}</button></span>;
}

// Asking the server. What is on screen stays until there is an answer.

type Changed = { git: boolean; files: ChangedFile[]; more: number; problem?: string };
function useChanged(sessionId: string, version: string, wanted: boolean): Changed | undefined {
  const [changed, setChanged] = useState<Changed>();
  useEffect(() => {
    if (!wanted) return;
    let on = true;
    client.changes(sessionId).then(
      (next) => on && setChanged(next.git ? next : { git: false, files: [], more: 0 }),
      () => on && setChanged((old) => (old && !old.problem ? old : { git: true, files: [], more: 0, problem: "The changes could not be loaded." })),
    );
    return () => void (on = false);
  }, [sessionId, version, wanted]);
  return changed;
}

function useListings(sessionId: string, version: string, open: ReadonlySet<string>, wanted: boolean): ReadonlyMap<string, Listing> {
  const [listings, setListings] = useState<ReadonlyMap<string, Listing>>(new Map());
  /** The version of the last question about each folder. */
  const asked = useRef(new Map<string, string>());
  useEffect(() => {
    if (!wanted) return;
    for (const folder of shownFolders(listings, open)) {
      if (asked.current.get(folder) === version) continue;
      asked.current.set(folder, version);
      const keep = (next: Listing) => {
        if (asked.current.get(folder) === version) setListings((old) => new Map(old).set(folder, next));
      };
      client.files(sessionId, folder).then(keep, (error: unknown) => keep({ problem: words(error) }));
    }
  }, [sessionId, version, open, wanted, listings]);
  return listings;
}

type Found = { paths: string[]; more: boolean; problem?: string };
function useFound(sessionId: string, query: string | undefined): Found | undefined {
  const [found, setFound] = useState<Found>();
  const wanted = query?.trim() ?? "";
  useEffect(() => {
    if (wanted === "") return setFound(undefined);
    const request = new AbortController();
    const timer = setTimeout(() => {
      client.find(sessionId, wanted, request.signal).then(setFound, (error: unknown) => {
        if (!request.signal.aborted) setFound({ paths: [], more: false, problem: words(error) });
      });
    }, PAUSE);
    return () => {
      clearTimeout(timer);
      request.abort();
    };
  }, [sessionId, wanted]);
  return found;
}

// The list

type Row = TreeRow & { detail?: string };
const plainRow = (path: string, i: number, all: unknown[], detail: string): Row => ({ kind: "file", path, name: splitPath(path).name, depth: 0, open: false, at: i + 1, of: all.length, detail });
const changedRows = (changed: Changed | undefined): Row[] =>
  (changed?.files ?? []).map((file, i, all) => plainRow(file.path, i, all, [splitPath(file.path).folder, changeWords(file)].filter(Boolean).join(", ")));
const foundRows = (found: Found | undefined): Row[] => (found?.paths ?? []).map((path, i, all) => plainRow(path, i, all, splitPath(path).folder));

function emptyWords(list: "changed" | "all" | "found", query: string | undefined, changed: Changed | undefined, found: Found | undefined): string {
  if (list === "changed") return !changed ? "Loading" : changed.git ? "There are no changes." : "This folder doesn't use Git, so ADE can't show its changes.";
  return !query?.trim() ? "Type a part of a name" : found ? "Nothing found" : "Searching";
}

/** One element has the focus and the keys. Only the rows in view are in the page. */
function List({ id, tree, label, rows, at, go, pick, keyDown }: {
  id: string; tree: boolean; label: string; rows: Row[]; at: number; go: (to: number) => void; pick: (row: Row) => void; keyDown: (event: KeyboardEvent) => void;
}) {
  const scroller = useRef<HTMLDivElement>(null);
  const { start, end } = useVisible(scroller, rows.length, ROW);
  useLayoutEffect(() => {
    const element = scroller.current!;
    const top = PADDING + at * ROW;
    if (top < element.scrollTop + PADDING) element.scrollTop = top - PADDING;
    else if (top + ROW + PADDING > element.scrollTop + element.clientHeight) element.scrollTop = top + ROW + PADDING - element.clientHeight;
  }, [at]);
  return (
    <div
      ref={scroller} id={id} className="file-list" data-main role={tree ? "tree" : "listbox"} aria-label={label} tabIndex={0} aria-activedescendant={`${id}-${at}`} onKeyDown={keyDown}
    >
      <div role="presentation" style={{ height: rows.length * ROW }}>
        <div role="presentation" style={{ transform: `translateY(${start * ROW}px)` }}>
          {rows.slice(start, end).map((row, i) => (
            <div
              key={`${row.kind} ${row.path}`} id={`${id}-${start + i}`} className={`file-row ${row.kind}`} data-testid="file" data-path={row.path} data-active={start + i === at || undefined}
              role={tree ? "treeitem" : "option"} aria-selected={start + i === at} aria-level={tree ? row.depth + 1 : undefined} aria-expanded={row.kind === "folder" ? row.open : undefined}
              aria-setsize={row.of} aria-posinset={row.at} aria-disabled={row.kind === "link" || row.kind === "note" || undefined}
              title={row.kind === "note" ? undefined : shown(row.path)} style={{ paddingLeft: 10 + row.depth * 16 }} onClick={() => { go(start + i); pick(row); }}
            >
              {tree && (row.kind === "folder" ? <Icon name={row.open ? "down" : "right"} size={12} /> : <span className="file-gap" />)}
              {row.kind !== "note" && <Icon name={row.kind === "folder" ? "folder" : "file"} />}
              <span className="file-name code-order">{shown(row.name)}</span>
              {row.kind === "link" ? <span className="file-detail">link, not followed</span> : row.detail && <span className="file-detail code-order">{shown(row.detail)}</span>}
            </div>
          ))}
        </div>
      </div>
    </div>
  );
}

// One file

function FileView({ sessionId, target, version, deleted, retry }: { sessionId: string; target: OpenFile; version: string; deleted: boolean; retry: () => void }) {
  const { path, line } = target;
  const [file, setFile] = useState<FileContent>();
  const [problem, setProblem] = useState("");
  useEffect(() => {
    const request = new AbortController();
    client.file(sessionId, path, request.signal).then((next) => {
      setFile(next);
      setProblem("");
    }, (error: unknown) => {
      if (!request.signal.aborted) setProblem(words(error));
    });
    return () => request.abort();
  }, [sessionId, path, version]);

  const place = `${sessionId} ${path}`;
  const text = useMemo(() => fileLines(file && !file.binary ? file.text : ""), [file]);
  const scroller = useRef<HTMLDivElement>(null);
  const { start, end } = useVisible(scroller, text.lines.length, LINE, ({ scrollTop }) => places.set(place, scrollTop));
  const loaded = file !== undefined;
  useLayoutEffect(() => {
    // A few lines before the one that was asked for.
    if (loaded) scroller.current!.scrollTop = line === undefined ? (places.get(place) ?? 0) : Math.max(0, line - 4) * LINE;
  }, [loaded, target]);

  const lines = [];
  for (let i = start; i < end; i++) {
    lines.push(
      <div key={i} className={i + 1 === line ? "line here" : "line"}>
        <span className="number">{i + 1}</span>
        <span className="code-order">{lineText(text.lines[i]!)}</span>
      </div>,
    );
  }
  const note = problem ? (deleted ? "This file was deleted." : problem)
    : !file ? "Loading"
    : file.image ? undefined
    : file.binary ? `This file is not text. It has ${size(file.bytes)}.`
    : file.text === "" ? "This file is empty." : undefined;
  return (
    <>
      <div
        ref={scroller} className="lines file-lines" data-main data-testid="file-view" tabIndex={0} role="group" aria-label={`Content of ${shown(splitPath(path).name)}`}
        style={{ "--digits": String(text.lines.length).length } as React.CSSProperties}
      >
        {note !== undefined ? (
          <p className="note">
            {note}
            {problem && (deleted ? <button type="button" className="quiet-button" onClick={() => entry.seeChanges?.()}>See changes</button> : <button type="button" className="quiet-button" onClick={retry}>Try again</button>)}
          </p>
        ) : file!.image ? <FileImage sessionId={sessionId} image={file!.image} /> : (
          <div style={{ height: text.lines.length * LINE, minWidth: `calc(${Math.min(text.longest, LONGEST_LINE + 40)}ch + 80px)` }}>
            <div style={{ transform: `translateY(${start * LINE}px)` }}>{lines}</div>
          </div>
        )}
      </div>
      {file && !problem && !file.binary && !file.image && (file.cut || text.cut) && <p className="files-note">This is only the start of the file. It has {size(file.bytes)}</p>}
    </>
  );
}

/** As much room as the panel usually has. A narrower one only makes the image smaller. */
const ROOM = 440;

function FileImage({ sessionId, image }: { sessionId: string; image: Image }) {
  const shape = { ...aloneSize(image, ROOM), cut: false };
  const failed = useSyncExternalStore(subscribePictures, () => pictureOf(sessionId, image, shape).failed);
  return (
    <>
      {/* It stays in the page when it failed, because it holds on to the attempt. */}
      <div className="file-image" hidden={failed}><div style={{ width: shape.width, aspectRatio: `${shape.width} / ${shape.height}` }}><Picture from={sessionId} image={image} {...shape} /></div></div>
      {failed && <p className="note">The image could not be loaded. <button type="button" className="quiet-button" onClick={() => retryPicture(sessionId, image, shape)}>Try again</button></p>}
    </>
  );
}

const lineText = (line: string) => shown(line.length > LONGEST_LINE ? `${line.slice(0, LONGEST_LINE)} … ${line.length - LONGEST_LINE} more characters` : line);
