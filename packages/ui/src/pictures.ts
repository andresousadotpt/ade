import type { Image } from "@ade/client";
import { client, frameStore } from "./core.ts";
import { serverOfDraft } from "./drafts.ts";

// Small pictures of images. The file is fetched with our own credentials, drawn small once, and then let go.
// The page only ever shows a `blob:` address that was made here, and gives it back when nobody uses it.

export type Shape = { width: number; height: number; /** Cut from the bottom to fill the shape, or shown whole inside it. */ cut: boolean };
export type Picture = { url: string | undefined; failed: boolean };
type Entry = { /** The session or the draft that it belongs to, for its server. */ from: string; image: Image; shape: Shape; picture: Picture; users: number; work: AbortController | undefined };

/** Pictures that nobody shows now, for when the user scrolls back. */
const MOST_IDLE = 40;
/** Each one can need the memory of a whole large photo for a moment. */
const AT_ONCE = 3;
const NOTHING: Picture = { url: undefined, failed: false };

const entries = new Map<string, Entry>();
const store = frameStore();
export const subscribePictures = store.subscribe;

const keyOf = (from: string, image: Image, { width, height, cut }: Shape) => `${serverOfDraft(from)}:${image.id}:${Math.round(width)}x${Math.round(height)}:${cut}`;

/** Draws an image so that it fits the shape, in the pixels of this screen. It is never made larger. */
export async function drawSmall(file: Blob, { width, height, cut }: Shape): Promise<Blob> {
  const bitmap = await createImageBitmap(file);
  try {
    const density = Math.min(3, window.devicePixelRatio || 1);
    const across = (width * density) / bitmap.width;
    const down = (height * density) / bitmap.height;
    const scale = Math.min(1, cut ? Math.max(across, down) : Math.min(across, down));
    const canvas = document.createElement("canvas");
    canvas.width = Math.max(1, Math.round(Math.min(bitmap.width * scale, cut ? width * density : Number.POSITIVE_INFINITY)));
    canvas.height = Math.max(1, Math.round(Math.min(bitmap.height * scale, cut ? height * density : Number.POSITIVE_INFINITY)));
    const context = canvas.getContext("2d")!;
    context.imageSmoothingQuality = "high";
    const part = { width: canvas.width / scale, height: canvas.height / scale };
    context.drawImage(bitmap, (bitmap.width - part.width) / 2, 0, part.width, part.height, 0, 0, canvas.width, canvas.height);
    return await new Promise<Blob>((resolve, reject) => canvas.toBlob((blob) => (blob ? resolve(blob) : reject(new Error("not drawn"))), "image/webp", 0.9));
  } finally {
    bitmap.close();
  }
}

let working = 0;
const queue: (() => void)[] = [];
async function turn(): Promise<void> {
  if (working >= AT_ONCE) await new Promise<void>((resolve) => queue.push(resolve));
  working++;
}
function done(): void {
  working--;
  queue.shift()?.();
}

async function load(entry: Entry): Promise<void> {
  const work = (entry.work = new AbortController());
  await turn();
  let picture: Picture;
  try {
    work.signal.throwIfAborted();
    const small = await drawSmall(await client.at(serverOfDraft(entry.from)).image(entry.image, work.signal), entry.shape);
    work.signal.throwIfAborted();
    picture = { url: URL.createObjectURL(small), failed: false };
  } catch {
    if (work.signal.aborted) return;
    picture = { url: undefined, failed: true };
  } finally {
    done();
  }
  entry.work = undefined;
  entry.picture = picture;
  store.changed();
}

/** Someone shows this picture. Call the returned function when that ends. */
export function usePictureOf(from: string, image: Image, shape: Shape): () => void {
  const key = keyOf(from, image, shape);
  let entry = entries.get(key);
  if (!entry) entry = { from, image, shape, picture: NOTHING, users: 0, work: undefined };
  // The newest at the end.
  entries.delete(key);
  entries.set(key, entry);
  if (!entry.work && (!entry.picture.url || entry.picture.failed)) void load(entry);
  entry.users++;
  return () => {
    if (--entry.users === 0) tidy();
  };
}

export const pictureOf = (from: string, image: Image, shape: Shape): Picture => entries.get(keyOf(from, image, shape))?.picture ?? NOTHING;

export function retryPicture(from: string, image: Image, shape: Shape): void {
  const entry = entries.get(keyOf(from, image, shape));
  if (!entry || entry.work) return;
  entry.picture = NOTHING;
  store.changed();
  void load(entry);
}

function drop(key: string, { work, picture }: Entry): void {
  work?.abort();
  if (picture.url) URL.revokeObjectURL(picture.url);
  entries.delete(key);
}

function tidy(): void {
  // A component that is drawn again lets go and takes hold in one go.
  queueMicrotask(() => {
    const idle = [...entries].filter(([, { users }]) => users === 0);
    for (const [key, entry] of idle) if (!entry.picture.url) drop(key, entry);
    for (const [key, entry] of idle.slice(0, Math.max(0, idle.length - MOST_IDLE))) if (entries.has(key)) drop(key, entry);
  });
}

export function forgetPictures(): void {
  for (const [key, entry] of [...entries]) drop(key, entry);
}

client.subscribeConnected(() => {
  for (const { from, image, shape, picture, users } of [...entries.values()]) if (picture.failed && users > 0 && client.isConnected(from)) retryPicture(from, image, shape);
});
