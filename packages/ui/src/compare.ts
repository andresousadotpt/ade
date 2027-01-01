import type { PlacedImage } from "@ade/client";
import { pairLabels } from "./image-layout.ts";

// Which two images are compared, and how.

export type Way = "side" | "slider";

const pairOf = (all: readonly PlacedImage[], row: number) => {
  const images = all.filter((one) => one.row === row).map(({ image }) => image);
  return pairLabels(images) && images;
};

/** The image to compare with: the other one of a pair, or the last one before it with the same name, or its neighbour. */
export function otherOf(all: readonly PlacedImage[], at: number): number {
  const { row, image } = all[at]!;
  if (pairOf(all, row)) return all[at + 1]?.row === row ? at + 1 : at - 1;
  const same = all.slice(0, at).findLastIndex((one) => one.image.name === image.name && one.image.name !== "" && one.image.id !== image.id);
  return same >= 0 ? same : at > 0 ? at - 1 : at + 1;
}

/** What stands on the two images. The first one is the older one. */
export function labelsOf(all: readonly PlacedImage[], older: number, newer: number): [string, string] {
  const [one, two] = [all[older]!, all[newer]!];
  if (one.image.name === two.image.name || (one.row === two.row && pairOf(all, one.row))) return ["Before", "After"];
  return [one.image.name || "Image", two.image.name || "Image"];
}

/** Tall images have room beside each other. */
export const wayFor = ({ width, height }: { width: number; height: number }): Way => (height > width ? "side" : "slider");
