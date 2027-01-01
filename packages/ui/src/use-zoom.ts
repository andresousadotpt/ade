import { useEffect, useLayoutEffect, useRef, useState, type PointerEvent, type RefObject } from "react";
import { actual, fitted, keepIn, zoomAt, type Size, type View } from "./zoom.ts";

const STEP = 1.25;
/** How far a finger goes for the next image, and how soon a second touch counts as a double one. */
const SWIPE = 60;
const DOUBLE = 300;

export type Point = { x: number; y: number };
/** What a finger or the mouse does instead of moving the image. */
export type Drag = { start: (at: Point) => void; move: (at: Point) => void; /** `moved` is in pixels. */ end: (at: Point, moved: number) => void; cancel: () => void };
type Options = {
  stage: RefObject<HTMLDivElement | null>;
  /** Two images side by side move together, and each one has half of the stage. */
  panes: 1 | 2;
  /** Puts everything where it belongs. React only hears the number. */
  draw: (view: View, image: Size) => void;
  drag: Drag | undefined;
  swiped: (step: 1 | -1) => void;
};

/** Zooms and moves what is on a stage, with buttons, keys, the wheel, the mouse and fingers. */
export function useZoom(options: Options) {
  const now = useRef(options);
  now.current = options;
  const where = useRef<View & { image: Size; fit: boolean }>(undefined);
  const [percent, setPercent] = useState(100);
  const [fits, setFits] = useState(true);

  const room = (): Size => {
    const { stage, panes } = now.current;
    return { width: stage.current!.clientWidth / panes, height: stage.current!.clientHeight };
  };
  const put = (next: View, image: Size, fit = false) => {
    where.current = { ...next, image, fit };
    now.current.draw(next, image);
    setPercent(Math.round(next.scale * devicePixelRatio * 100));
    setFits(fit);
  };
  const toFit = () => { if (where.current) put(fitted(where.current.image, room(), devicePixelRatio), where.current.image, true); };
  /** The same place in an image of the same size, so that two can be compared with the arrow keys. */
  const show = (image: Size) => {
    const old = where.current;
    if (old && !old.fit && old.image.width === image.width && old.image.height === image.height) put(keepIn(old, image, room()), image);
    else put(fitted(image, room(), devicePixelRatio), image, true);
  };
  const middle = (): Point => { const { width, height } = room(); return { x: width / 2, y: height / 2 }; };
  const toScale = (scale: number, point = middle()) => {
    const old = where.current;
    if (old) put(zoomAt(old, scale, point, old.image, room(), devicePixelRatio), old.image);
  };
  const by = (x: number, y: number) => {
    const old = where.current;
    if (old) put(keepIn({ scale: old.scale, x: old.x + x, y: old.y + y }, old.image, room()), old.image, old.fit);
  };
  const toggle = (point: Point) => {
    const old = where.current;
    if (!old) return;
    if (old.fit && Math.abs(old.scale - actual(devicePixelRatio)) > 0.001) toScale(actual(devicePixelRatio), point);
    else if (old.fit) toScale(2 * actual(devicePixelRatio), point);
    else toFit();
  };
  /** Moves as little as it needs to show this point of the stage. */
  const reveal = ({ x, y }: Point, margin = 40) => {
    const { width, height } = room();
    const out = (at: number, size: number) => (at < margin ? margin - at : at > size - margin ? size - margin - at : 0);
    by(out(x, width), out(y, height));
  };

  const pointOf = (event: { clientX: number; clientY: number }): Point => {
    const { left, top } = now.current.stage.current!.getBoundingClientRect();
    return { x: event.clientX - left, y: event.clientY - top };
  };
  /** The same point in the pane where it is. */
  const inPane = ({ x, y }: Point): Point => ({ x: x % room().width, y });

  const latest = useRef({ toFit, toScale, by });
  latest.current = { toFit, toScale, by };
  useEffect(() => {
    const element = now.current.stage.current!;
    const resized = new ResizeObserver(() => (where.current?.fit ? latest.current.toFit() : latest.current.by(0, 0)));
    resized.observe(element);
    const wheel = (event: WheelEvent) => {
      event.preventDefault();
      const unit = event.deltaMode === 1 ? 16 : 1;
      const { toScale, by } = latest.current;
      // A pinch on a trackpad comes as a wheel with Ctrl.
      if (event.ctrlKey || event.metaKey) toScale((where.current?.scale ?? 1) * Math.exp(-event.deltaY * unit * (event.ctrlKey ? 0.01 : 0.002)), inPane(pointOf(event)));
      else by(-event.deltaX * unit, -event.deltaY * unit);
    };
    element.addEventListener("wheel", wheel, { passive: false });
    return () => {
      resized.disconnect();
      element.removeEventListener("wheel", wheel);
    };
  }, []);
  // What React has drawn since is put in its place, too.
  useLayoutEffect(() => { if (where.current) now.current.draw(where.current, where.current.image); });

  const fingers = useRef(new Map<number, Point>());
  const moved = useRef({ x: 0, y: 0, many: false, drags: undefined as Drag | undefined });
  const touched = useRef({ at: 0, x: 0, y: 0 });
  const onPointerDown = (event: PointerEvent) => {
    if (event.button !== 0) return;
    now.current.stage.current!.setPointerCapture(event.pointerId);
    const at = pointOf(event);
    if (fingers.current.size === 0) {
      moved.current = { x: 0, y: 0, many: false, drags: now.current.drag };
      moved.current.drags?.start(at);
    }
    fingers.current.set(event.pointerId, at);
    if (fingers.current.size === 1) return;
    moved.current.many = true;
    moved.current.drags?.cancel();
    moved.current.drags = undefined;
  };
  const onPointerMove = (event: PointerEvent) => {
    const before = fingers.current.get(event.pointerId);
    if (!before) return;
    const at = pointOf(event);
    const other = [...fingers.current].find(([id]) => id !== event.pointerId)?.[1];
    fingers.current.set(event.pointerId, at);
    if (other) {
      const size = (a: Point) => Math.max(1, Math.hypot(a.x - other.x, a.y - other.y));
      const center = (a: Point) => ({ x: (a.x + other.x) / 2, y: (a.y + other.y) / 2 });
      const [from, to] = [center(before), center(at)];
      toScale((where.current?.scale ?? 1) * (size(at) / size(before)), inPane(to));
      by(to.x - from.x, to.y - from.y);
      return;
    }
    moved.current.x += at.x - before.x;
    moved.current.y += at.y - before.y;
    if (moved.current.drags) moved.current.drags.move(at);
    else by(at.x - before.x, at.y - before.y);
  };
  const onPointerUp = (event: PointerEvent) => {
    if (!fingers.current.delete(event.pointerId) || fingers.current.size > 0) return;
    const { x, y, many, drags } = moved.current;
    const way = Math.hypot(x, y);
    const at = pointOf(event);
    if (event.type === "pointercancel") return drags?.cancel();
    if (drags) return drags.end(at, way);
    if (many) return;
    if (way < 8) {
      const { at: last, x: lastX, y: lastY } = touched.current;
      const twice = event.timeStamp - last < DOUBLE && Math.hypot(at.x - lastX, at.y - lastY) < 30;
      touched.current = { at: twice ? 0 : event.timeStamp, ...at };
      if (twice) toggle(inPane(at));
    } else if (event.pointerType === "touch" && where.current?.fit && Math.abs(x) > SWIPE && Math.abs(x) > Math.abs(y) * 1.5) now.current.swiped(x < 0 ? 1 : -1);
  };

  return {
    where, percent, fits, show, toFit, by, reveal,
    toActual: () => toScale(actual(devicePixelRatio)),
    larger: () => toScale((where.current?.scale ?? 1) * STEP),
    smaller: () => toScale((where.current?.scale ?? 1) / STEP),
    pointers: { onPointerDown, onPointerMove, onPointerUp, onPointerCancel: onPointerUp },
  };
}
