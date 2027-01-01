// Where an image is on the stage of the viewer. Everything is in CSS pixels, and `scale` is CSS pixels for one image pixel.

export type Size = { width: number; height: number };
export type View = { scale: number; x: number; y: number };

const LARGEST = 8;
/** Around an image that fits, where there is room for it. */
const MARGIN = 24;

/** One image pixel for one pixel of the screen. */
export const actual = (density: number): number => 1 / density;

/** All of it is visible. It is never enlarged. */
export function fitScale(image: Size, stage: Size, density: number): number {
  const margin = Math.min(stage.width, stage.height) > 480 ? MARGIN * 2 : 0;
  return Math.min(actual(density), (stage.width - margin) / image.width, (stage.height - margin) / image.height);
}

/** In the middle when it is smaller than the stage, and otherwise without empty space at its edges. */
export function keepIn({ scale, x, y }: View, image: Size, stage: Size): View {
  const one = (at: number, size: number, room: number) => (size <= room ? (room - size) / 2 : Math.min(0, Math.max(room - size, at)));
  return { scale, x: one(x, image.width * scale, stage.width), y: one(y, image.height * scale, stage.height) };
}

export const fitted = (image: Size, stage: Size, density: number): View => keepIn({ scale: fitScale(image, stage, density), x: 0, y: 0 }, image, stage);

/** Another scale, with the same part of the image under the point. */
export function zoomAt(view: View, wanted: number, point: { x: number; y: number }, image: Size, stage: Size, density: number): View {
  const scale = Math.min(LARGEST * actual(density), Math.max(Math.min(fitScale(image, stage, density), view.scale), wanted));
  const part = scale / view.scale;
  return keepIn({ scale, x: point.x - (point.x - view.x) * part, y: point.y - (point.y - view.y) * part }, image, stage);
}

const ENDINGS = { "image/png": "png", "image/jpeg": "jpg", "image/gif": "gif", "image/webp": "webp" } as const;

/** A name for the file that the user saves. The name comes from an agent, and its ending may say something else than the file is. */
export function fileName(name: string, type: keyof typeof ENDINGS): string {
  const ending = ENDINGS[type];
  const base = (name.split(/[\\/]/).at(-1) ?? "").replace(/[\p{C}<>:"|?*]/gu, "").replace(/^[\s.]+/, "").replace(/\.(png|jpe?g|gif|webp)$/i, "").slice(0, 100).trim();
  return `${base || "image"}.${ending}`;
}
