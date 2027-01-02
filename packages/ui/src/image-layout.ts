import type { Image } from "@ade/client";
import { metrics } from "./metrics.ts";

// Sizes of images in the chat, so that their space is there before they are. The style sheet has the same shapes.

/** Tiles on screen at most. The last one then says how many more there are. */
export const MOST_TILES = 6;
const GAP = 8;
/** One image keeps its own shape inside these. */
const ALONE = { width: 420, height: 280, part: 0.65 };
/** Width and height of a tile, by the number of tiles in a row. */
const SHAPES = { 2: [332, 208], 3: [218, 136] } as const;
/** Thumbnails of a message of the user, and of what a tool gave. */
export const SMALL = 96;

/** Wider than this is no longer a phone: an image alone then takes at most 65%. */
const NARROW = 480;

/** The size of one image alone. It is never enlarged. */
export function aloneSize({ width, height }: Pick<Image, "width" | "height">, room: number): { width: number; height: number } {
  const widest = Math.min(ALONE.width, room > NARROW ? room * ALONE.part : room);
  const scale = Math.min(1, widest / width, ALONE.height / height);
  return { width: Math.max(1, width * scale), height: Math.max(1, height * scale) };
}

export const columns = (count: number): 2 | 3 => (count === 2 || count === 4 ? 2 : 3);

/**
 * Before and after on a phone: side by side in the shape of the first one, because there the difference has to be seen
 * without opening them. The words are above, in a line with the height of `LABEL`.
 */
export const PAIR = { room: 400, gap: 12, label: 24 } as const;
export const pairShape = ([first]: readonly Pick<Image, "width" | "height">[]): number => (first ? Math.min(1.8, Math.max(0.6, first.height / first.width)) : 1);

/** The height of a group of images in a space of this width. */
export function groupHeight(images: readonly Image[], room: number): number {
  const count = Math.min(images.length, MOST_TILES);
  if (count === 0) return 0;
  if (metrics.apart && pairLabels(images)) return ((Math.min(room, PAIR.room) - PAIR.gap) / 2) * pairShape(images) + PAIR.label * metrics.scale;
  if (count === 1) return aloneSize(images[0]!, room).height;
  const across = columns(count);
  const [width, height] = SHAPES[across];
  const rows = Math.ceil(count / across);
  return rows * (((room - GAP * (across - 1)) / across) * height) / width + (rows - 1) * GAP;
}

/** The height of rows of small thumbnails. */
export function smallHeight(count: number, room: number): number {
  const across = Math.max(1, Math.floor((room + GAP) / (SMALL + GAP)));
  const rows = Math.ceil(count / across);
  return rows === 0 ? 0 : rows * (SMALL + GAP);
}

/** A screenshot of a phone is shown whole. Everything else is cut from the bottom, because the top says what it is. */
export function tileFit({ width, height }: Pick<Image, "width" | "height">): "whole" | "top" | "full_page" {
  const tall = height / width;
  return tall > 2.6 ? "full_page" : tall >= 1.2 ? "whole" : "top";
}

/** "Before" and "After", when the agent calls two images so. */
export function pairLabels(images: readonly Pick<Image, "name">[]): [string, string] | undefined {
  if (images.length !== 2) return undefined;
  const words = images.map(({ name }) => name.toLowerCase().split(/[^\p{L}]+/u));
  return words[0]!.includes("before") && words[1]!.includes("after") ? ["Before", "After"] : undefined;
}
