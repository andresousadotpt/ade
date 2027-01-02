import type { Image, ImageComment } from "@ade/client";
import type { Size, View } from "./zoom.ts";

// Comments on places in images. What the user wrote in the viewer waits here until it goes into the message.

/** A part of an image, in thousandths of its width and height. A point has no size. */
export type Place = Pick<ImageComment, "x" | "y" | "width" | "height">;
export type Comment = Place & { key: number; text: string };
export type Commented = { image: Image; comments: readonly Comment[] };
type Point = { x: number; y: number };

export const MOST_COMMENTS = 20;
export const LONGEST_COMMENT = 2_000;
const WHOLE = 1_000;
/** A shorter way with the mouse is a click. */
const SHORTEST = 5;
const GAP = 16;

export const countOf = (comments: number): string => (comments === 1 ? "1 comment" : `${comments} comments`);

let keys = 0;
export const withKeys = (comments: readonly (Place & { text: string })[]): Comment[] => comments.map(({ x, y, width, height, text }) => ({ key: ++keys, x, y, width, height, text }));

/** What is not in the message yet, by session. */
const waiting = new Map<string, readonly Commented[]>();
const NOTHING: readonly Commented[] = [];
export const waitingComments = (sessionId: string): readonly Commented[] => waiting.get(sessionId) ?? NOTHING;
export function keepComments(sessionId: string, all: readonly Commented[]): void {
  const left = all.filter(({ comments }) => comments.length > 0);
  if (left.length > 0) waiting.set(sessionId, left);
  else waiting.delete(sessionId);
}
export const forgetComments = (): void => waiting.clear();

/** Adds a comment to those of an image, or replaces the one with its key. */
export function withComment(all: readonly Commented[], image: Image, comment: Comment): Commented[] {
  const here = all.find((one) => one.image.id === image.id);
  if (!here) return [...all, { image, comments: [comment] }];
  return all.map((one) => (one === here ? { image, comments: replaced(one.comments, comment) ?? [...one.comments, comment] } : one));
}
export const replaced = (comments: readonly Comment[], comment: Comment): Comment[] | undefined =>
  comments.some(({ key }) => key === comment.key) ? comments.map((old) => (old.key === comment.key ? comment : old)) : undefined;

// Places

const inside = (value: number) => Math.round(Math.min(WHOLE, Math.max(0, value)));

/** The part of the image at a point of the stage. The nearest one when the point is beside the image. */
export const pointAt = (point: Point, { scale, x, y }: View, { width, height }: Size): Point => ({ x: inside(((point.x - x) / scale / width) * WHOLE), y: inside(((point.y - y) / scale / height) * WHOLE) });

/** How many pixels of the screen a point is away from the image. */
export function away(point: Point, { scale, x, y }: View, { width, height }: Size): number {
  const out = (at: number, start: number, size: number) => Math.max(start - at, at - start - size, 0);
  return Math.max(out(point.x, x, width * scale), out(point.y, y, height * scale));
}

/** The area between two points, or one point when there is nearly nothing between them on the screen. */
export function placeBetween(from: Point, to: Point, moved = Number.POSITIVE_INFINITY): Place {
  const [width, height] = [Math.abs(to.x - from.x), Math.abs(to.y - from.y)];
  if (moved < SHORTEST || width === 0 || height === 0) return { ...(moved < SHORTEST ? from : to), width: 0, height: 0 };
  return { x: Math.min(from.x, to.x), y: Math.min(from.y, to.y), width, height };
}

/** Where a place is on the stage. */
export function onStage(place: Place, { scale, x, y }: View, image: Size): Point & Size {
  const [across, down] = [(image.width * scale) / WHOLE, (image.height * scale) / WHOLE];
  return { x: x + place.x * across, y: y + place.y * down, width: place.width * across, height: place.height * down };
}

/** Puts a box at the right of a place, or at the left when only that side has room, and keeps it on the stage. */
export function beside(place: Point & Size, box: Size, stage: Size): Point {
  const right = stage.width - place.x - place.width;
  const x = right >= Math.min(place.x, box.width + 2 * GAP) ? place.x + place.width + GAP : place.x - GAP - box.width;
  const fit = (at: number, size: number, room: number) => Math.max(GAP, Math.min(room - size - GAP, at));
  return { x: fit(x, box.width, stage.width), y: fit(place.y + place.height / 2 - box.height / 2, box.height, stage.height) };
}
