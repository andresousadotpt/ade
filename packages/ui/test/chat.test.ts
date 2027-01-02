import type { Image } from "@ade/client";
import { describe, expect, it } from "vitest";
import { imagesIn, refusal } from "../src/image-files.ts";
import { filePath } from "../src/file-path.ts";
import { aloneSize, groupHeight, pairLabels, pairShape, smallHeight, tileFit } from "../src/image-layout.ts";
import { setMetrics } from "../src/metrics.ts";
import { stepWords } from "../src/plan-words.ts";
import { fileName, fitted, keepIn, zoomAt } from "../src/zoom.ts";

const image = (width: number, height: number, name = "a.png"): Image => ({ id: "1", name, type: "image/png", width, height, bytes: 1 });

describe("images in the chat", () => {
  it("keeps the shape of one image, and never enlarges it", () => {
    expect(aloneSize(image(100, 50), 672)).toEqual({ width: 100, height: 50 });
    expect(aloneSize(image(1_000, 1_000), 672)).toEqual({ width: 280, height: 280 });
    expect(aloneSize(image(4_000, 400), 400).width).toBeCloseTo(400);
    expect(aloneSize(image(20_000, 1), 672).height).toBe(1);
  });

  it("knows the height of a group before it is drawn", () => {
    const some = (count: number) => Array.from({ length: count }, () => image(800, 600));
    expect(groupHeight(some(2), 672)).toBeCloseTo(208);
    expect(groupHeight(some(3), 670)).toBeCloseTo(136);
    expect(groupHeight(some(4), 672)).toBeCloseTo(424);
    expect(groupHeight(some(40), 670)).toBe(groupHeight(some(6), 670));
    expect([smallHeight(1, 672), smallHeight(6, 672), smallHeight(7, 672)]).toEqual([104, 104, 208]);
  });

  it("shows before and after in their own shape on a phone", () => {
    const pair = [image(400, 600, "before.png"), image(400, 900, "after.png")];
    expect([pairShape(pair), pairShape([image(390, 844)]), pairShape([image(1_600, 400)]), pairShape([])]).toEqual([1.5, 1.8, 0.6, 1]);
    const desktop = groupHeight(pair, 360);
    setMetrics({ apart: true, scale: 2 });
    expect([groupHeight(pair, 312), groupHeight(pair, 2_000)]).toEqual([150 * 1.5 + 48, 194 * 1.5 + 48]);
    // Two other images are as they were.
    expect(groupHeight([image(400, 600), image(400, 900)], 360)).toBe(desktop);
    setMetrics({ apart: false, scale: 1 });
  });

  it("shows a phone whole and calls a pair before and after", () => {
    expect([tileFit(image(750, 1_334)), tileFit(image(1_600, 1_000)), tileFit(image(800, 9_000))]).toEqual(["whole", "top", "full_page"]);
    expect(pairLabels([{ name: "checkout-before.png" }, { name: "checkout-after.png" }])).toEqual(["Before", "After"]);
    expect(pairLabels([{ name: "beforehand.png" }, { name: "after.png" }])).toBeUndefined();
  });
});

describe("the viewer", () => {
  const stage = { width: 1_000, height: 600 };
  it("fits an image without enlarging it, in the middle", () => {
    expect(fitted({ width: 100, height: 100 }, stage, 2)).toEqual({ scale: 0.5, x: 475, y: 275 });
    expect(fitted({ width: 1_000, height: 5_520 }, stage, 1).scale).toBeCloseTo(0.1);
  });
  it("zooms at the pointer, and leaves no empty space at the edges", () => {
    const size = { width: 4_000, height: 4_000 };
    const before = keepIn({ scale: 1, x: -500, y: -500 }, size, stage);
    const after = zoomAt(before, 2, { x: 300, y: 200 }, size, stage, 1);
    expect([(300 - after.x) / after.scale, (200 - after.y) / after.scale]).toEqual([800, 700]);
    expect(keepIn({ scale: 1, x: 50, y: -9_999 }, size, stage)).toEqual({ scale: 1, x: 0, y: -3_400 });
  });
  it("saves under a harmless name with the right ending", () => {
    expect(fileName("../../.bash_profile", "image/png")).toBe("bash_profile.png");
    expect(fileName("cat\u202Egnp.exe", "image/jpeg")).toBe("catgnp.exe.jpg");
    expect(fileName("shot.PNG", "image/webp")).toBe("shot.webp");
    expect(fileName("///", "image/gif")).toBe("image.gif");
  });
});

describe("files and words", () => {
  it("only gives paths inside the folder", () => {
    expect(filePath("/work/shop", "/work/shop/src/a.ts:12")).toEqual({ path: "src/a.ts", line: 12 });
    expect(filePath("/work/shop", "./src/a.ts#L7")).toEqual({ path: "src/a.ts", line: 7 });
    for (const text of ["/work/shopping/a.ts", "../a.ts", "src/../../a", "~/a", "/etc/passwd", ""]) expect(filePath("/work/shop", text)).toBeUndefined();
    expect(filePath(null, "a.ts")).toBeUndefined();
  });

  it("says where the agent is in its plan", () => {
    const plan = (...states: ("pending" | "in_progress" | "completed")[]) => states.map((status, i) => ({ text: `do ${i + 1}`, status }));
    expect(stepWords(plan("completed", "in_progress", "pending"))).toBe("Step 2 of 3: do 2");
    expect(stepWords(plan("completed", "pending"))).toBe("Step 2 of 2: do 2");
    expect(stepWords(plan("completed", "completed"))).toBe("All 2 steps are done");
  });

  it("takes images from a paste, but not the picture of copied text", () => {
    const file = new File(["x"], "shot.png", { type: "image/png" });
    const data = (text: string) => ({ files: [file] as unknown as FileList, getData: () => text });
    expect(imagesIn(data(""))).toEqual([file]);
    expect(imagesIn(data("shot.png"))).toEqual([file]);
    expect(imagesIn(data("Cells\tfrom a table"))).toEqual([]);
    expect(refusal({ name: "a.svg", type: "image/svg+xml", size: 1 })).toContain("is not a PNG");
    expect(refusal({ name: "a.png", type: "image/png", size: 11 * 1024 * 1024 })).toContain("larger than 10 MB");
    expect(refusal({ name: "a.png", type: "image/png", size: 10 })).toBeUndefined();
  });
});
