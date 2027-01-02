import type { Image, PlacedImage } from "@ade/client";
import { expect, test } from "vitest";
import { labelsOf, otherOf, wayFor } from "../src/compare.ts";
import { away, beside, onStage, placeBetween, pointAt, replaced, withComment, withKeys } from "../src/image-comments.ts";

const image = (id: string, name = id): Image => ({ id, type: "image/png", width: 400, height: 800, bytes: 1, name });
const size = { width: 400, height: 800 };

test("a place is the same part of the image at every zoom level", () => {
  for (const scale of [0.25, 0.5, 1, 3.7, 8]) {
    const view = { scale, x: -37.5, y: 12 };
    const point = { x: view.x + 100 * scale, y: view.y + 600 * scale };
    const place = { ...pointAt(point, view, size), width: 100, height: 50 };
    expect(place).toEqual({ x: 250, y: 750, width: 100, height: 50 });
    const { x, y, width, height } = onStage(place, view, size);
    expect([x, y, width, height].map((n) => Math.round(n * 1000) / 1000)).toEqual([point.x, point.y, 40 * scale, 40 * scale].map((n) => Math.round(n * 1000) / 1000));
  }
});

test("a point beside the image counts for its edge", () => {
  const view = { scale: 1, x: 100, y: 0 };
  expect(pointAt({ x: 90, y: 900 }, view, size)).toEqual({ x: 0, y: 1000 });
  expect(away({ x: 90, y: 400 }, view, size)).toBe(10);
  expect(away({ x: 300, y: 830 }, view, size)).toBe(30);
  expect(away({ x: 300, y: 400 }, view, size)).toBe(0);
});

test("a drag in any direction gives an area, and a click gives a point", () => {
  const [a, b] = [{ x: 300, y: 100 }, { x: 100, y: 250 }];
  expect(placeBetween(a, b)).toEqual({ x: 100, y: 100, width: 200, height: 150 });
  expect(placeBetween(b, a)).toEqual(placeBetween(a, b));
  expect(placeBetween(a, { x: 301, y: 101 }, 2)).toEqual({ ...a, width: 0, height: 0 });
  expect(placeBetween(a, a)).toEqual({ ...a, width: 0, height: 0 });
});

test("the field stands on the side with more room, and never outside of the stage", () => {
  const [box, stage] = [{ width: 320, height: 120 }, { width: 1000, height: 600 }];
  expect(beside({ x: 200, y: 300, width: 100, height: 40 }, box, stage)).toEqual({ x: 316, y: 260 });
  expect(beside({ x: 500, y: 300, width: 100, height: 40 }, box, stage)).toEqual({ x: 616, y: 260 });
  expect(beside({ x: 700, y: 0, width: 100, height: 40 }, box, stage)).toEqual({ x: 364, y: 16 });
  expect(beside({ x: 0, y: 590, width: 1000, height: 10 }, box, stage)).toEqual({ x: 664, y: 464 });
});

test("a comment is added to its image, or replaces the one with its key", () => {
  const [one, two] = withKeys([{ x: 1, y: 2, width: 0, height: 0, text: "one" }, { x: 3, y: 4, width: 0, height: 0, text: "two" }]);
  let all = withComment([], image("a"), one!);
  all = withComment(all, image("b"), two!);
  all = withComment(all, image("a"), { ...one!, text: "changed" });
  expect(all.map(({ image, comments }) => [image.id, comments.map(({ text }) => text)])).toEqual([["a", ["changed"]], ["b", ["two"]]]);
  expect(replaced([one!], two!)).toBe(undefined);
});

test("an image is compared with the one before it that shows the same", () => {
  const all: PlacedImage[] = [
    { row: 1, image: image("a", "login.png") }, { row: 3, image: image("b", "checkout-before.png") }, { row: 3, image: image("c", "checkout-after.png") },
    { row: 7, image: image("d", "other.png") }, { row: 9, image: image("e", "login.png") },
  ];
  expect(all.map((_, at) => otherOf(all, at))).toEqual([1, 2, 1, 2, 0]);
  expect(labelsOf(all, 1, 2)).toEqual(["Before", "After"]);
  expect(labelsOf(all, 0, 4)).toEqual(["Before", "After"]);
  expect(labelsOf(all, 0, 3)).toEqual(["login.png", "other.png"]);
  expect([wayFor({ width: 390, height: 844 }), wayFor({ width: 1440, height: 900 })]).toEqual(["side", "slider"]);
});
