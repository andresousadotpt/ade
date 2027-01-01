import type { Image, PlacedImage, SessionView } from "@ade/client";
import { memo, useEffect, useLayoutEffect, useRef, useState, type KeyboardEvent, type PointerEvent } from "react";
import { client, computerName, entry, list } from "./core.ts";
import { showHidden } from "./hidden-characters.ts";
import { Icon } from "./icons.tsx";
import { tileFit } from "./image-layout.ts";
import { Picture } from "./picture.tsx";
import { closeViewer, type Shown } from "./viewer-store.ts";
import { actual, fileName, fitted, keepIn, zoomAt, type Size, type View } from "./zoom.ts";

/** Whole images that are kept: the one on screen and its neighbours. */
const KEPT = 3;
const STEP = 1.25;
const PAN = 60;
/** How far a finger goes for the next image, and how soon a second touch counts as a double one. */
const SWIPE = 60;
const DOUBLE = 300;

type Full = { url: string; blob: Blob };

/** The whole files of the images around the one on screen. All of them are let go when the viewer closes. */
class Files {
  #kept = new Map<string, Promise<Full>>();
  #closed = new AbortController();

  get(image: Image): Promise<Full> {
    const kept = this.#kept.get(image.id);
    this.#kept.delete(image.id);
    const full = kept ?? client.image(image, this.#closed.signal).then((blob) => {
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
/** The number of an image inside its row. */
const nthOf = (all: readonly PlacedImage[], at: number): number => {
  let first = at;
  while (first > 0 && all[first - 1]!.row === all[at]!.row) first--;
  return at - first;
};

export default function Viewer({ first }: { first: Shown }) {
  const dialog = useRef<HTMLDialogElement>(null);
  const stage = useRef<HTMLDivElement>(null);
  const picture = useRef<HTMLImageElement>(null);
  const [view] = useState(() => { const { view } = list.getRange(); return view?.id === first.sessionId ? view : undefined; });
  const [all, setAll] = useState(() => imagesInMemory(view));
  const [at, setAt] = useState(() => Math.max(0, all.findIndex(({ row }) => row === first.row) + first.nth));
  const [full, setFull] = useState<Full & { image: Image }>();
  const [problem, setProblem] = useState("");
  const [said, setSaid] = useState("");
  const [percent, setPercent] = useState(100);
  const [fits, setFits] = useState(true);
  const files = useRef<Files>(undefined);
  const where = useRef<View & { image: Size; fit: boolean }>(undefined);
  const placed = all[at];
  const image = placed?.image;
  const spot = useRef<Shown>(first);
  if (placed) spot.current = { sessionId: first.sessionId, row: placed.row, nth: nthOf(all, at), id: placed.image.id };

  // Opening and closing

  const close = () => closeViewer(spot.current);
  useLayoutEffect(() => {
    const element = dialog.current!;
    element.showModal();
    element.focus();
    files.current = new Files();
    return () => {
      files.current!.close();
      element.close();
    };
  }, []);
  useEffect(() => {
    let on = true;
    client.images(first.sessionId).then((images) => {
      const now = spot.current;
      const at = images.findIndex(({ row }) => row === now.row) + now.nth;
      if (!on || images[at]?.image.id !== now.id) return;
      setAll(images);
      setAt(at);
    }, (error: unknown) => console.warn("images", error));
    return () => void (on = false);
  }, [first]);

  // The place of the image. React only hears the number.

  const room = (): Size => ({ width: stage.current!.clientWidth, height: stage.current!.clientHeight });
  const put = (next: View, size: Size, fit = false) => {
    where.current = { ...next, image: size, fit };
    const { style } = picture.current!;
    style.width = `${size.width}px`;
    style.height = `${size.height}px`;
    style.transform = `translate(${next.x}px, ${next.y}px) scale(${next.scale})`;
    setPercent(Math.round(next.scale * devicePixelRatio * 100));
    setFits(fit);
  };
  const toFit = () => { if (where.current) put(fitted(where.current.image, room(), devicePixelRatio), where.current.image, true); };
  const middle = () => { const { width, height } = room(); return { x: width / 2, y: height / 2 }; };
  const toScale = (scale: number, point = middle()) => {
    const now = where.current;
    if (now) put(zoomAt(now, scale, point, now.image, room(), devicePixelRatio), now.image);
  };
  const by = (x: number, y: number) => {
    const now = where.current;
    if (now) put(keepIn({ scale: now.scale, x: now.x + x, y: now.y + y }, now.image, room()), now.image, now.fit);
  };
  const toggle = (point: { x: number; y: number }) => {
    const now = where.current;
    if (!now) return;
    if (now.fit && Math.abs(now.scale - actual(devicePixelRatio)) > 0.001) toScale(actual(devicePixelRatio), point);
    else if (now.fit) toScale(2 * actual(devicePixelRatio), point);
    else toFit();
  };
  const go = (step: number) => setAt((old) => Math.min(all.length - 1, Math.max(0, old + step)));

  useEffect(() => {
    if (!image) return;
    let on = true;
    setProblem("");
    files.current!.get(image).then(async (next) => {
      const ready = new window.Image();
      ready.src = next.url;
      await ready.decode();
      if (!on) return;
      const size = { width: ready.naturalWidth, height: ready.naturalHeight };
      const old = where.current;
      picture.current!.src = next.url;
      // The same place in an image of the same size, so that two can be compared with the arrow keys.
      if (old && !old.fit && old.image.width === size.width && old.image.height === size.height) put(old, size);
      else put(fitted(size, room(), devicePixelRatio), size, true);
      setFull({ ...next, image });
      for (const near of [all[at + 1], all[at - 1]]) if (near) files.current!.get(near.image).catch(() => {});
      // Asking for the neighbours must not push this one out.
      void files.current!.get(image);
    }).catch(() => { if (on) setProblem("This image couldn't be loaded"); });
    return () => void (on = false);
  }, [image?.id]);

  useEffect(() => {
    const element = stage.current!;
    const resized = new ResizeObserver(() => {
      const now = where.current;
      if (now?.fit) toFit();
      else by(0, 0);
    });
    resized.observe(element);
    const wheel = (event: WheelEvent) => {
      event.preventDefault();
      const unit = event.deltaMode === 1 ? 16 : 1;
      const { left, top } = element.getBoundingClientRect();
      // A pinch on a trackpad comes as a wheel with Ctrl.
      if (event.ctrlKey || event.metaKey) toScale((where.current?.scale ?? 1) * Math.exp(-event.deltaY * unit * (event.ctrlKey ? 0.01 : 0.002)), { x: event.clientX - left, y: event.clientY - top });
      else by(-event.deltaX * unit, -event.deltaY * unit);
    };
    element.addEventListener("wheel", wheel, { passive: false });
    return () => {
      resized.disconnect();
      element.removeEventListener("wheel", wheel);
    };
  }, []);

  // Fingers and the mouse

  const fingers = useRef(new Map<number, { x: number; y: number }>());
  const moved = useRef({ x: 0, y: 0, many: false });
  const touched = useRef({ at: 0, x: 0, y: 0 });
  const pointOf = (event: PointerEvent) => {
    const { left, top } = stage.current!.getBoundingClientRect();
    return { x: event.clientX - left, y: event.clientY - top };
  };
  const down = (event: PointerEvent) => {
    if (event.button !== 0) return;
    stage.current!.setPointerCapture(event.pointerId);
    if (fingers.current.size === 0) moved.current = { x: 0, y: 0, many: false };
    fingers.current.set(event.pointerId, pointOf(event));
    if (fingers.current.size > 1) moved.current.many = true;
  };
  const move = (event: PointerEvent) => {
    const before = fingers.current.get(event.pointerId);
    if (!before) return;
    const now = pointOf(event);
    const other = [...fingers.current].find(([id]) => id !== event.pointerId)?.[1];
    fingers.current.set(event.pointerId, now);
    if (other) {
      const size = (a: typeof now) => Math.max(1, Math.hypot(a.x - other.x, a.y - other.y));
      const center = (a: typeof now) => ({ x: (a.x + other.x) / 2, y: (a.y + other.y) / 2 });
      const [from, to] = [center(before), center(now)];
      toScale((where.current?.scale ?? 1) * (size(now) / size(before)), to);
      by(to.x - from.x, to.y - from.y);
      return;
    }
    moved.current.x += now.x - before.x;
    moved.current.y += now.y - before.y;
    by(now.x - before.x, now.y - before.y);
  };
  const up = (event: PointerEvent) => {
    if (!fingers.current.delete(event.pointerId) || fingers.current.size > 0 || event.type === "pointercancel") return;
    const { x, y, many } = moved.current;
    if (many) return;
    if (Math.hypot(x, y) < 8) {
      const point = pointOf(event);
      const { at, x: lastX, y: lastY } = touched.current;
      const twice = event.timeStamp - at < DOUBLE && Math.hypot(point.x - lastX, point.y - lastY) < 30;
      touched.current = { at: twice ? 0 : event.timeStamp, ...point };
      if (twice) toggle(point);
    } else if (event.pointerType === "touch" && where.current?.fit && Math.abs(x) > SWIPE && Math.abs(x) > Math.abs(y) * 1.5) go(x < 0 ? 1 : -1);
  };

  // What the user can do with it

  const say = (words: string) => {
    setSaid(words);
    setTimeout(() => setSaid((old) => (old === words ? "" : old)), 2_000);
  };
  const copy = () => {
    if (!full) return;
    navigator.clipboard.write([new ClipboardItem({ "image/png": asPng(full.blob) })]).then(() => say("Copied"), () => say("This image couldn't be copied"));
  };
  const save = () => {
    if (!full) return;
    const link = document.createElement("a");
    link.href = full.url;
    link.download = fileName(full.image.name, full.image.type);
    link.click();
  };
  const keyDown = (event: KeyboardEvent) => {
    const main = event.metaKey || event.ctrlKey;
    const arrow = { ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowUp: [0, -1], ArrowDown: [0, 1] }[event.key];
    if (main && event.key.toLowerCase() === "c") copy();
    else if (main && event.key.toLowerCase() === "s") save();
    else if (main) return;
    else if (arrow && event.shiftKey) by(-arrow[0]! * PAN, -arrow[1]! * PAN);
    else if (arrow?.[0]) go(arrow[0]);
    else if (event.key === "0") toFit();
    else if (event.key === "1") toScale(actual(devicePixelRatio));
    else if (event.key === "+" || event.key === "=") toScale((where.current?.scale ?? 1) * STEP);
    else if (event.key === "-") toScale((where.current?.scale ?? 1) / STEP);
    else return;
    event.preventDefault();
  };

  const name = showHidden(image?.name || "Image").text;
  const waiting = !problem && full?.image.id !== image?.id;
  return (
    <dialog ref={dialog} className="viewer" data-testid="viewer" aria-label="Images of this session" tabIndex={-1} onKeyDown={keyDown} onCancel={(event) => { event.preventDefault(); close(); }} onClose={close}>
      <header>
        <h2 title={name}>{name}</h2>
        <p role="status">{said || `${at + 1} of ${all.length}${entry.phone ? "" : ` in this session, from ${computerName()}`}`}</p>
        <button type="button" data-testid="viewer-copy" aria-label="Copy" disabled={!full} onClick={copy}><Icon name="copy" /><span>Copy</span></button>
        <button type="button" data-testid="viewer-save" aria-label="Save" disabled={!full} onClick={save}><Icon name="save" /><span>Save</span></button>
        <button type="button" data-testid="viewer-close" aria-label="Close" onClick={close}><Icon name="close" /></button>
      </header>
      <div ref={stage} className="viewer-stage" data-busy={waiting || undefined} onPointerDown={down} onPointerMove={move} onPointerUp={up} onPointerCancel={up}>
        <img ref={picture} alt={name} draggable={false} hidden={problem !== "" || !full} />
        {problem && <p role="alert">{problem}</p>}
      </div>
      <footer>
        <Strip all={all} at={at} view={view} pick={setAt} />
        {!entry.phone && (
          <div className="viewer-zoom">
            <button type="button" data-testid="viewer-fit" aria-pressed={fits} onClick={toFit}>Fit</button>
            <button type="button" aria-label="Smaller" onClick={() => toScale((where.current?.scale ?? 1) / STEP)}><Icon name="minus" size={14} /></button>
            <output data-testid="viewer-percent">{percent}%</output>
            <button type="button" aria-label="Larger" onClick={() => toScale((where.current?.scale ?? 1) * STEP)}><Icon name="plus" size={14} /></button>
            <button type="button" data-testid="viewer-actual" aria-label="Actual size" onClick={() => toScale(actual(devicePixelRatio))}>1:1</button>
          </div>
        )}
      </footer>
    </dialog>
  );
}

/** Every image of the session, with a line between turns. A picture loads when it comes near. */
const Strip = memo(function Strip({ all, at, view, pick }: { all: PlacedImage[]; at: number; view: SessionView | undefined; pick: (at: number) => void }) {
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
          aria-current={i === at || undefined} aria-label={showHidden(image.name || "Image").text} tabIndex={i === at ? 0 : -1} onClick={() => pick(i)}
        >
          {near.has(i) && <Picture image={image} width={56} height={40} cut={tileFit(image) !== "whole"} />}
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
