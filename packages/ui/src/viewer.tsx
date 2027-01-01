import { serverOf, type Image, type PlacedImage, type SessionView } from "@ade/client";
import { memo, useCallback, useEffect, useLayoutEffect, useRef, useState, type CSSProperties, type KeyboardEvent, type PointerEvent } from "react";
import { addComments, changeComments } from "./attachments.ts";
import { useAttachments } from "./attach.tsx";
import { labelsOf, otherOf, wayFor, type Way } from "./compare.ts";
import { focusComposer } from "./composer-text.ts";
import { client, entry, list, serverByKey } from "./core.ts";
import { showHidden } from "./hidden-characters.ts";
import { Icon } from "./icons.tsx";
import { away, beside, keepComments, MOST_COMMENTS, onStage, placeBetween, pointAt, replaced, waitingComments, withComment, withKeys, type Comment, type Commented, type Place } from "./image-comments.ts";
import { tileFit } from "./image-layout.ts";
import { Picture } from "./picture.tsx";
import { serverName } from "./server-words.ts";
import { useZoom, type Drag, type Point } from "./use-zoom.ts";
import { CommentBox, CommentList, Marks, type Group, type Writing } from "./viewer-comments.tsx";
import { closeViewer, type Shown } from "./viewer-store.ts";
import { fileName, type Size, type View } from "./zoom.ts";

/** Whole images that are kept: the one on screen, its neighbours, and one to compare with. */
const KEPT = 4;
const PAN = 60;
/** So much of the image the cross moves with one key, in thousandths. */
const CROSS = 10;
/** A click this far beside the image still counts for its edge. */
const NEAR = 24;
/** How the user wants to compare, until the app closes. */
let chosenWay: Way | undefined;

type Full = { url: string; blob: Blob };
type Ready = Full & { image: Image; size: Size };

/** The whole files of the images around the one on screen. All of them are let go when the viewer closes. */
class Files {
  #kept = new Map<string, Promise<Full>>();
  #closed = new AbortController();
  #sessionId: string;

  constructor(sessionId: string) {
    this.#sessionId = sessionId;
  }

  get(image: Image): Promise<Full> {
    const kept = this.#kept.get(image.id);
    this.#kept.delete(image.id);
    const full = kept ?? client.image(this.#sessionId, image, this.#closed.signal).then((blob) => {
      if (this.#closed.signal.aborted) throw new Error("closed");
      return { url: URL.createObjectURL(blob), blob };
    });
    this.#kept.set(image.id, full);
    if (!kept) full.catch(() => this.#kept.delete(image.id));
    for (const [id, old] of [...this.#kept].slice(0, -KEPT)) this.#drop(id, old);
    return full;
  }
  #drop(id: string, full: Promise<Full>): void {
    this.#kept.delete(id);
    full.then(({ url }) => URL.revokeObjectURL(url), () => {});
  }
  close(): void {
    this.#closed.abort();
    for (const [id, full] of [...this.#kept]) this.#drop(id, full);
  }
}

/** What is in memory, until the server says what the whole session has. */
function imagesInMemory(view: SessionView | undefined): PlacedImage[] {
  const all: PlacedImage[] = [];
  for (let row = 0; view && row < view.state.rowCount; row++) {
    const found = view.state.row(row);
    if (found && "images" in found) for (const image of found.images ?? []) all.push({ row, image });
  }
  return all;
}
/** Where an image is that someone asked for. From the composer, only its id is known. */
function indexOf(all: readonly PlacedImage[], { row, nth, id }: Shown): number {
  const at = all.findIndex((one) => one.row === row) + nth;
  return all[at]?.row === row && all[at]?.image.id === id ? at : all.findLastIndex(({ image }) => image.id === id);
}
/** The number of an image inside its row. */
const nthOf = (all: readonly PlacedImage[], at: number): number => {
  let first = at;
  while (first > 0 && all[first - 1]!.row === all[at]!.row) first--;
  return at - first;
};

export default function Viewer({ first }: { first: Shown }) {
  const { sessionId } = first;
  const dialog = useRef<HTMLDialogElement>(null);
  const stage = useRef<HTMLDivElement>(null);
  const [view] = useState(() => { const { view } = list.getRange(); return view?.id === sessionId ? view : undefined; });
  const [all, setAll] = useState(() => imagesInMemory(view));
  const [at, setAt] = useState(() => indexOf(all, first));
  /** The image to compare with. */
  const [other, setOther] = useState<number>();
  /** What is on the stage: one image, or the older one and the newer one. */
  const [ready, setReady] = useState<Ready[]>([]);
  const [problem, setProblem] = useState("");
  const [said, setSaid] = useState("");
  const files = useRef<Files>(undefined);
  const placed = all[at];
  const image = placed?.image;
  const spot = useRef<Shown>(first);
  if (placed) spot.current = { sessionId, row: placed.row, nth: nthOf(all, at), id: placed.image.id };

  // Opening and closing

  const close = () => {
    finishWriting();
    closeViewer(spot.current);
  };
  useLayoutEffect(() => {
    const element = dialog.current!;
    element.showModal();
    element.focus();
    files.current = new Files(sessionId);
    return () => {
      files.current!.close();
      element.close();
    };
  }, []);
  useEffect(() => {
    let on = true;
    client.images(sessionId).then((images) => {
      const at = indexOf(images, spot.current);
      if (!on || at < 0) return;
      setAll(images);
      setAt(at);
      // Images only come to the end, and those in memory can miss some at the start.
      setOther((old) => (old === undefined ? undefined : otherOf(images, at)));
    }, (error: unknown) => console.warn("images", error));
    return () => void (on = false);
  }, [first]);

  // What is on the stage

  const comparing = other !== undefined && all[other] !== undefined;
  const [older, newer] = comparing ? [Math.min(at, other), Math.max(at, other)] : [at, at];
  const second = comparing ? all[other]!.image : undefined;
  const [way, setWay] = useState<Way>("side");
  const [split, setSplit] = useState(50);
  const pictures = useRef<(HTMLImageElement | null)[]>([]);
  const marks = useRef<HTMLDivElement>(null);
  const box = useRef<HTMLDivElement>(null);

  const put = (view: View, size: Size) => {
    ready.forEach((one, i) => {
      const style = pictures.current[i]?.style;
      if (!style) return;
      style.width = `${one.size.width}px`;
      style.height = `${one.size.height}px`;
      style.transform = `translate(${view.x}px, ${view.y}px) scale(${view.scale})`;
    });
    if (marks.current) {
      const { style } = marks.current;
      style.width = `${size.width * view.scale}px`;
      style.height = `${size.height * view.scale}px`;
      style.transform = `translate(${view.x}px, ${view.y}px)`;
    }
    if (box.current && writing) {
      const room = { width: stage.current!.clientWidth, height: stage.current!.clientHeight };
      const { x, y } = beside(onStage(writing.place, view, size), { width: box.current.offsetWidth, height: box.current.offsetHeight }, room);
      box.current.style.transform = `translate(${Math.round(x)}px, ${Math.round(y)}px)`;
    }
  };
  const go = (step: number) => {
    finishWriting();
    if (!comparing) return setAt((old) => Math.min(all.length - 1, Math.max(0, old + step)));
    const next = other + step === at ? at + step : other + step;
    if (all[next]) setOther(next);
  };
  const pick = (next: number) => {
    finishWriting();
    if (!comparing) setAt(next);
    else if (next !== at) setOther(next);
  };
  const latestPick = useRef(pick);
  latestPick.current = pick;
  const pickTile = useCallback((next: number) => latestPick.current(next), []);

  useEffect(() => {
    if (!image) return;
    let on = true;
    setProblem("");
    const wanted = second ? [all[older]!.image, all[newer]!.image] : [image];
    Promise.all(wanted.map(async (image): Promise<Ready> => {
      const full = await files.current!.get(image);
      const drawn = new window.Image();
      drawn.src = full.url;
      await drawn.decode();
      return { ...full, image, size: { width: drawn.naturalWidth, height: drawn.naturalHeight } };
    })).then((next) => {
      if (!on) return;
      setReady(next);
      if (second) return;
      for (const near of [all[at + 1], all[at - 1]]) if (near) files.current!.get(near.image).catch(() => {});
      // Asking for the neighbours must not push this one out.
      void files.current!.get(image);
    }).catch(() => { if (on) setProblem("This image couldn't be loaded"); });
    return () => void (on = false);
  }, [image?.id, second?.id]);

  // Comments

  const session = client.sessions().find((one) => one.id === sessionId);
  const canComment = !entry.phone && session?.live === true;
  const [commenting, setCommenting] = useState(false);
  const [writing, setWriting] = useState<Writing>();
  const [choosing, setChoosing] = useState<Place>();
  const [cross, setCross] = useState<Point & { from?: Point }>();
  const [waiting, setWaiting] = useState(() => waitingComments(sessionId));
  const attached = useAttachments(sessionId).all;
  const groups: Group[] = [];
  const collect = ({ image, comments }: Commented, added: boolean) => {
    if (comments.length === 0) return;
    let group = groups.find((one) => one.image.id === image.id);
    if (!group) groups.push((group = { image, comments: [] }));
    group.comments.push(...comments.map((comment) => ({ ...comment, added })));
  };
  for (const { image, comments } of attached) if (image) collect({ image, comments }, true);
  for (const one of waiting) collect(one, false);
  const comments = groups.find((group) => group.image.id === image?.id)?.comments ?? [];
  const count = groups.reduce((sum, group) => sum + group.comments.length, 0);
  const keep = (next: readonly Commented[]) => {
    keepComments(sessionId, next);
    const kept = waitingComments(sessionId);
    setWaiting(kept);
    return kept;
  };

  const ids = useRef(0);
  const write = ({ x, y, width, height }: Place, { key, text }: Pick<Writing, "key" | "text"> = { key: undefined, text: "" }) => setWriting({ place: { x, y, width, height }, text, key, id: ++ids.current });
  const written = () => box.current?.querySelector("textarea")?.value ?? "";
  /** A new place moves the comment that is being written. */
  const choose = (place: Place) => {
    setChoosing(undefined);
    if (writing) setWriting({ ...writing, text: written(), place });
    else if (count >= MOST_COMMENTS) say(`At most ${MOST_COMMENTS} comments fit in one message`);
    else write(place);
  };
  const leaveWriting = () => {
    setWriting(undefined);
    dialog.current!.focus();
  };
  /** Gives what is not in the message yet. */
  const save = (text: string): readonly Commented[] => {
    leaveWriting();
    setCross(undefined);
    if (!writing || !image) return waiting;
    const comment: Comment = writing.key === undefined ? withKeys([{ ...writing.place, text }])[0]! : { ...writing.place, text, key: writing.key };
    const holder = attached.find((one) => replaced(one.comments, comment));
    if (!holder) return keep(withComment(waiting, image, comment));
    changeComments(sessionId, holder.key, replaced(holder.comments, comment)!);
    return waiting;
  };
  /** When the user goes on without a word about it, the comment is saved. Only Escape and Cancel throw it away. */
  const finishWriting = () => {
    const text = written().trim();
    if (writing && text !== "") return save(text);
    setWriting(undefined);
    return waiting;
  };
  const remove = (key: number) => {
    const without = (comments: readonly Comment[]) => comments.filter((comment) => comment.key !== key);
    const holder = attached.find((one) => one.comments.some((comment) => comment.key === key));
    if (holder) changeComments(sessionId, holder.key, without(holder.comments));
    else keep(waiting.map((one) => ({ ...one, comments: without(one.comments) })));
    leaveWriting();
  };
  const open = (on: Image, comment: Comment) => {
    finishWriting();
    setOther(undefined);
    setCommenting(canComment);
    if (on.id !== image?.id) setAt(indexOf(all, { sessionId, row: -1, nth: 0, id: on.id }));
    write(comment, comment);
  };
  const add = () => {
    const problem = addComments(sessionId, finishWriting());
    if (problem !== undefined) return say(problem);
    keep([]);
    closeViewer(spot.current, () => focusComposer(sessionId));
  };

  const from = useRef<Point>({ x: 0, y: 0 });
  const thousandth = (point: Point) => pointAt(point, zoom.where.current!, zoom.where.current!.image);
  const drag: Drag = {
    start: (point) => { from.current = point; },
    move: (point) => {
      setCross(undefined);
      const place = placeBetween(thousandth(from.current), thousandth(point), Math.hypot(point.x - from.current.x, point.y - from.current.y));
      setChoosing(place.width > 0 ? place : undefined);
    },
    end: (point, moved) => {
      setChoosing(undefined);
      const now = zoom.where.current;
      if (!now || away(from.current, now, now.image) > NEAR) return;
      setCross(undefined);
      choose(placeBetween(thousandth(from.current), thousandth(point), moved));
    },
    cancel: () => setChoosing(undefined),
  };
  const zoom = useZoom({ stage, panes: ready.length === 2 && way === "side" ? 2 : 1, draw: put, drag: commenting && ready.length === 1 ? drag : undefined, swiped: go });
  const moveCross = (x: number, y: number, area: boolean) => {
    const now = zoom.where.current;
    if (!now || writing) return;
    const middle = () => thousandth({ x: stage.current!.clientWidth / 2, y: stage.current!.clientHeight / 2 });
    const old = cross ?? middle();
    const fit = (value: number) => Math.min(1_000, Math.max(0, value));
    // The first key shows where it is.
    const next = cross ? { x: fit(old.x + x * CROSS), y: fit(old.y + y * CROSS) } : old;
    const start = area ? (cross?.from ?? old) : undefined;
    setCross({ ...next, ...(start ? { from: start } : {}) });
    setChoosing(start ? placeBetween(start, next) : undefined);
    zoom.reveal(onStage({ ...next, width: 0, height: 0 }, now, now.image));
  };

  // Both images of a comparison move together, as if they were one that is as large as the larger one.
  useLayoutEffect(() => {
    if (ready.length > 0) zoom.show({ width: Math.max(...ready.map(({ size }) => size.width)), height: Math.max(...ready.map(({ size }) => size.height)) });
  }, [ready, way]);

  // What the user can do with it

  const say = (words: string) => {
    setSaid(words);
    setTimeout(() => setSaid((old) => (old === words ? "" : old)), 2_000);
  };
  const full = ready.length === 1 ? ready[0] : undefined;
  const copy = () => {
    if (!full) return;
    navigator.clipboard.write([new ClipboardItem({ "image/png": asPng(full.blob) })]).then(() => say("Copied"), () => say("This image couldn't be copied"));
  };
  const saveFile = () => {
    if (!full) return;
    const link = document.createElement("a");
    link.href = full.url;
    link.download = fileName(full.image.name, full.image.type);
    link.click();
  };
  const stopCommenting = () => {
    setCommenting(false);
    finishWriting();
    setChoosing(undefined);
    setCross(undefined);
  };
  const toggleComments = () => {
    if (commenting) return stopCommenting();
    setOther(undefined);
    setCommenting(true);
  };
  const canCompare = !entry.phone && all.length > 1;
  const toggleCompare = () => {
    stopCommenting();
    if (comparing) return setOther(undefined);
    setOther(otherOf(all, at));
    setWay(chosenWay ?? wayFor(image!));
    setSplit(50);
  };
  const chooseWay = (next: Way) => setWay((chosenWay = next));
  /** One thing at a time. */
  const leave = () => {
    if (writing) leaveWriting();
    else if (commenting) stopCommenting();
    else if (comparing) setOther(undefined);
    else close();
  };

  const keyDown = (event: KeyboardEvent) => {
    if (event.nativeEvent.isComposing) return;
    // Before the browser closes the whole dialog.
    if (event.key === "Escape") {
      event.preventDefault();
      event.stopPropagation();
      return leave();
    }
    if (event.target instanceof HTMLTextAreaElement) return;
    const main = event.metaKey || event.ctrlKey;
    const key = event.key.toLowerCase();
    const arrow = { arrowleft: [-1, 0], arrowright: [1, 0], arrowup: [0, -1], arrowdown: [0, 1] }[key];
    if (main && key === "c") copy();
    else if (main && key === "s") saveFile();
    else if (main || event.altKey) return;
    else if (key === "c" && canComment) toggleComments();
    else if (key === "d" && canCompare) toggleCompare();
    else if (arrow && commenting) moveCross(arrow[0]!, arrow[1]!, event.shiftKey);
    else if (key === "enter" && commenting && cross && event.target === dialog.current) choose(placeBetween(cross.from ?? cross, cross));
    else if (arrow && event.shiftKey) zoom.by(-arrow[0]! * PAN, -arrow[1]! * PAN);
    else if (arrow?.[0]) go(arrow[0]);
    else if (key === "0") zoom.toFit();
    else if (key === "1") zoom.toActual();
    else if (key === "+" || key === "=") zoom.larger();
    else if (key === "-") zoom.smaller();
    else return;
    event.preventDefault();
  };

  const name = showHidden(image?.name || "Image").text;
  const isReady = ready.length === (comparing ? 2 : 1) && (comparing ? ready[0]!.image.id === all[older]!.image.id && ready[1]!.image.id === all[newer]!.image.id : ready[0]!.image.id === image?.id);
  const waits = !problem && !isReady;
  const labels = comparing ? labelsOf(all, older, newer).map((label) => showHidden(label).text) : [];
  const sizes = comparing && isReady ? ready.map(({ size }) => `${size.width} × ${size.height}`) : [];
  const about = comparing ? (sizes.length > 0 && sizes[0] !== sizes[1] ? `Sizes differ: ${sizes.join(" and ")}` : `with ${showHidden(all[other]!.image.name || "Image").text}`)
    : `${at + 1} of ${all.length}${entry.phone ? "" : ` in this session, from ${serverName(serverByKey(serverOf(sessionId)))}`}`;
  return (
    <dialog ref={dialog} className="viewer" data-testid="viewer" aria-label="Images of this session" tabIndex={-1} onKeyDown={keyDown} onCancel={(event) => { event.preventDefault(); leave(); }} onClose={close}>
      <header>
        <h2 title={name}>{name}</h2>
        <p role="status">{said || about}</p>
        {comparing && (
          <div className="ways" role="group" aria-label="How to compare">
            <button type="button" data-testid="compare-side" aria-pressed={way === "side"} onClick={() => chooseWay("side")}>Side by side</button>
            <button type="button" data-testid="compare-slider" aria-pressed={way === "slider"} onClick={() => chooseWay("slider")}>Slider</button>
          </div>
        )}
        {canComment && !comparing && <button type="button" data-testid="viewer-comment" aria-pressed={commenting} title="Comment  C" disabled={!full} onClick={toggleComments}><Icon name="comment" /><span>Comment</span></button>}
        {canCompare && <button type="button" data-testid="viewer-compare" aria-pressed={comparing} title="Compare  D" disabled={!image} onClick={toggleCompare}><Icon name="compare" /><span>Compare</span></button>}
        {!comparing && <button type="button" data-testid="viewer-copy" aria-label="Copy" disabled={!full} onClick={copy}><Icon name="copy" /><span>Copy</span></button>}
        {!comparing && <button type="button" data-testid="viewer-save" aria-label="Save" disabled={!full} onClick={saveFile}><Icon name="save" /><span>Save</span></button>}
        <button type="button" data-testid="viewer-close" aria-label="Close" onClick={close}><Icon name="close" /></button>
      </header>
      <div className="viewer-body">
        <div className="viewer-main">
          <div
            ref={stage} className="viewer-stage" data-busy={waits || undefined} data-commenting={commenting || undefined} data-way={ready.length === 2 ? way : undefined}
            style={{ "--split": `${split}%` } as CSSProperties} {...zoom.pointers}
          >
            {!problem && ready.map((one, i) => (
              <div key={i} className="layer">
                <img ref={(element) => { pictures.current[i] = element; }} src={one.url} alt={showHidden(one.image.name || "Image").text} draggable={false} />
                {labels[i] !== undefined && ready.length === 2 && <span className="tile-label">{labels[i]}</span>}
              </div>
            ))}
            {problem && <p role="alert">{problem}</p>}
            {full && isReady && !comparing && <Marks layer={marks} comments={comments} writing={writing} choosing={choosing} cross={cross} open={(comment) => open(image!, comment)} />}
            {comparing && ready.length === 2 && way === "slider" && <Slider split={split} change={setSplit} stage={stage} />}
          </div>
          {writing && full && isReady && !comparing && <CommentBox key={writing.id} box={box} writing={writing} save={save} cancel={leaveWriting} remove={writing.key === undefined ? undefined : () => remove(writing.key!)} />}
        </div>
        {image && !comparing && (commenting || groups.length > 0) && !entry.phone && <CommentList groups={groups} image={image} open={open} add={add} />}
      </div>
      <footer>
        <Strip sessionId={sessionId} all={all} at={at} other={comparing ? other : undefined} view={view} pick={pickTile} />
        {!entry.phone && (
          <div className="viewer-zoom">
            <button type="button" data-testid="viewer-fit" aria-pressed={zoom.fits} onClick={zoom.toFit}>Fit</button>
            <button type="button" aria-label="Smaller" onClick={zoom.smaller}><Icon name="minus" size={14} /></button>
            <output data-testid="viewer-percent">{zoom.percent}%</output>
            <button type="button" aria-label="Larger" onClick={zoom.larger}><Icon name="plus" size={14} /></button>
            <button type="button" data-testid="viewer-actual" aria-label="Actual size" onClick={zoom.toActual}>1:1</button>
          </div>
        )}
      </footer>
    </dialog>
  );
}

/** The line between two images that lie over each other. */
function Slider({ split, change, stage }: { split: number; change: (split: number) => void; stage: { current: HTMLDivElement | null } }) {
  const line = useRef<HTMLDivElement>(null);
  useEffect(() => line.current!.focus(), []);
  const fit = (value: number) => change(Math.min(100, Math.max(0, value)));
  const move = (event: PointerEvent) => {
    event.stopPropagation();
    if (!line.current!.hasPointerCapture(event.pointerId)) return;
    const { left, width } = stage.current!.getBoundingClientRect();
    fit(((event.clientX - left) / width) * 100);
  };
  const keyDown = (event: KeyboardEvent) => {
    const next = { ArrowLeft: split - 2, ArrowRight: split + 2, Home: 0, End: 100 }[event.key];
    if (next === undefined || event.shiftKey || event.metaKey || event.ctrlKey || event.altKey) return;
    event.preventDefault();
    event.stopPropagation();
    fit(next);
  };
  return (
    <div
      ref={line} className="slider" data-testid="slider" role="slider" tabIndex={0} aria-label="Line between the two images" aria-valuemin={0} aria-valuemax={100} aria-valuenow={Math.round(split)}
      onPointerDown={(event) => { event.stopPropagation(); if (event.button === 0) line.current!.setPointerCapture(event.pointerId); }} onPointerMove={move} onPointerUp={(event) => event.stopPropagation()} onKeyDown={keyDown}
    >
      <span />
    </div>
  );
}

/** Every image of the session, with a line between turns. A picture loads when it comes near. */
const Strip = memo(function Strip({ sessionId, all, at, other, view, pick }: { sessionId: string; all: PlacedImage[]; at: number; /** The one to compare with. */ other: number | undefined; view: SessionView | undefined; pick: (at: number) => void }) {
  const strip = useRef<HTMLDivElement>(null);
  const [near, setNear] = useState<ReadonlySet<number>>(new Set([at]));
  useEffect(() => {
    const observer = new IntersectionObserver((seen) => setNear((old) => {
      const next = new Set(old);
      for (const { target, isIntersecting } of seen) next[isIntersecting ? "add" : "delete"](Number((target as HTMLElement).dataset.at));
      return next;
    }), { root: strip.current, rootMargin: "0px 200px" });
    for (const tile of strip.current!.querySelectorAll("button")) observer.observe(tile);
    return () => observer.disconnect();
  }, [all]);
  useLayoutEffect(() => {
    const tile = strip.current!.querySelector<HTMLElement>(`[data-at="${at}"]`);
    if (tile) strip.current!.scrollLeft = tile.offsetLeft - (strip.current!.clientWidth - tile.offsetWidth) / 2;
  }, [at, all]);
  const turnOf = (row: number) => view?.turns.all?.findLast(({ start }) => start <= row)?.start;
  return (
    <div ref={strip} className="strip">
      {all.map(({ row, image }, i) => (
        <button
          key={i} type="button" data-at={i} className={i > 0 && turnOf(all[i - 1]!.row) !== turnOf(row) ? "new-turn" : undefined}
          aria-current={i === at || i === other || undefined} aria-label={showHidden(image.name || "Image").text} tabIndex={i === at ? 0 : -1} onClick={() => pick(i)}
        >
          {near.has(i) && <Picture from={sessionId} image={image} width={56} height={40} cut={tileFit(image) !== "whole"} />}
        </button>
      ))}
    </div>
  );
});

async function asPng(blob: Blob): Promise<Blob> {
  if (blob.type === "image/png") return blob;
  const bitmap = await createImageBitmap(blob);
  const canvas = document.createElement("canvas");
  canvas.width = bitmap.width;
  canvas.height = bitmap.height;
  canvas.getContext("2d")!.drawImage(bitmap, 0, 0);
  bitmap.close();
  return new Promise((resolve, reject) => canvas.toBlob((png) => (png ? resolve(png) : reject(new Error("not drawn"))), "image/png"));
}
