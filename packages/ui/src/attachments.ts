import type { Image, ImageComment } from "@ade/client";
import { client, frameStore } from "./core.ts";
import { serverOfDraft } from "./drafts.ts";
import { MOST_COMMENTS, withKeys, type Comment } from "./image-comments.ts";
import { refusal } from "./image-files.ts";
import { drawSmall } from "./pictures.ts";

// Images that wait in a composer until the message is sent. They outlive the composer, like its text.

export type Attachment = {
  key: number;
  name: string;
  /** From 0 to 1, while it is on its way. */
  part: number;
  /** The server has it. */
  image: Image | undefined;
  problem: string | undefined;
  preview: string | undefined;
  /** What the user wrote about places on it. */
  comments: readonly Comment[];
};
type Kept = Attachment & { file: Blob | undefined; upload: AbortController | undefined };
type List = { all: readonly Kept[]; note: string };

/** The form of a new session. Its images keep their file, because the user can choose another server. */
const FORM = "";
export const MOST = 10;
const PREVIEW = { width: 56, height: 56, cut: true };
const NOTHING: List = { all: [], note: "" };

const lists = new Map<string, List>();
const store = frameStore();
export const subscribeAttachments = store.subscribe;
/** By the id of a session, or "" for the form of a new one. */
export const attachmentsOf = (draft: string): { all: readonly Attachment[]; note: string } => lists.get(draft) ?? NOTHING;

function set(draft: string, part: Partial<List>): void {
  const next = { ...(lists.get(draft) ?? NOTHING), ...part };
  if (next.all.length === 0 && next.note === "") lists.delete(draft);
  else lists.set(draft, next);
  store.changed();
}
function change(draft: string, key: number, part: Partial<Kept>): boolean {
  let all = lists.get(draft)?.all ?? [];
  if (!all.some((one) => one.key === key)) {
    // It can have moved while it was on its way.
    const now = [...lists].find(([, list]) => list.all.some((one) => one.key === key));
    if (!now) return false;
    [draft, { all }] = now;
  }
  set(draft, { all: all.map((one) => (one.key === key ? { ...one, ...part } : one)) });
  return true;
}

let keys = 0;
export function attach(draft: string, files: readonly File[]): void {
  const before = lists.get(draft)?.all ?? [];
  const problems: string[] = [];
  const added: Kept[] = [];
  for (const file of files) {
    const problem = before.length + added.length >= MOST ? `At most ${MOST} images fit in one message` : refusal(file);
    if (problem !== undefined) problems.push(problem);
    else added.push({ key: ++keys, name: file.name || "Image", part: 0, image: undefined, problem: undefined, preview: undefined, comments: [], file, upload: undefined });
  }
  set(draft, { all: [...before, ...added], note: [...new Set(problems)].join(". ") });
  for (const one of added) {
    upload(draft, one.key);
    drawSmall(one.file!, PREVIEW).then((small) => {
      const preview = URL.createObjectURL(small);
      if (!change(draft, one.key, { preview })) URL.revokeObjectURL(preview);
    }, () => {});
  }
}

/** Images that the server already has, from a message that the user takes back. */
export function attachKept(draft: string, images: readonly Image[], comments: readonly ImageComment[] = []): void {
  if (images.length === 0) return;
  const kept = images.map((image): Kept => ({ key: ++keys, name: image.name, part: 1, image, problem: undefined, preview: undefined, comments: withKeys(comments.filter((one) => one.image === image.id)), file: undefined, upload: undefined }));
  set(draft, { all: [...kept, ...(lists.get(draft)?.all ?? [])] });
}

/** They go with a text that the user puts aside, and come back with it, before those that are there. Also while they are on their way. */
export function moveAttachments(from: string, to: string): void {
  const all = lists.get(from)?.all ?? [];
  set(from, { all: [], note: "" });
  if (all.length > 0) set(to, { all: [...all, ...(lists.get(to)?.all ?? [])] });
}

/** Comments go with their image, which comes along when it is not there yet. Says why when they can't. */
export function addComments(draft: string, wanted: readonly { image: Image; comments: readonly Comment[] }[]): string | undefined {
  const { all } = lists.get(draft) ?? NOTHING;
  const next = [...all];
  for (const { image, comments } of wanted) {
    const at = next.findIndex((one) => one.image?.id === image.id);
    if (at >= 0) next[at] = { ...next[at]!, comments: [...next[at]!.comments, ...comments] };
    else next.push({ key: ++keys, name: image.name, part: 1, image, problem: undefined, preview: undefined, comments, file: undefined, upload: undefined });
  }
  if (next.length > MOST) return `At most ${MOST} images fit in one message`;
  if (next.reduce((sum, one) => sum + one.comments.length, 0) > MOST_COMMENTS) return `At most ${MOST_COMMENTS} comments fit in one message`;
  set(draft, { all: next, note: "" });
  return undefined;
}

/** Changes the comments of an image in the message. The image goes when it was only there for them. */
export function changeComments(draft: string, key: number, comments: readonly Comment[]): void {
  const one = lists.get(draft)?.all.find((a) => a.key === key);
  if (!one) return;
  if (comments.length === 0 && one.comments.length > 0 && !one.preview) detach(draft, [key]);
  else change(draft, key, { comments });
}

export function upload(draft: string, key: number): void {
  const one = lists.get(draft)?.all.find((a) => a.key === key);
  if (!one?.file || one.upload || one.image) return;
  const upload = new AbortController();
  change(draft, key, { upload, part: 0, problem: undefined });
  client.at(serverOfDraft(draft)).uploadImage(one.file, { name: one.name, signal: upload.signal, progress: (part) => change(draft, key, { part }) }).then(
    (image) => change(draft, key, { image, part: 1, upload: undefined, ...(draft === FORM ? {} : { file: undefined }) }),
    (problem: Error) => { if (!upload.signal.aborted) change(draft, key, { problem: problem.message, upload: undefined }); },
  );
}

/** The form goes to another server now, which doesn't have the images yet. */
export function uploadAgain(): void {
  for (const { key, upload: old } of lists.get(FORM)?.all ?? []) {
    old?.abort();
    change(FORM, key, { image: undefined, upload: undefined });
    upload(FORM, key);
  }
}

export function detach(draft: string, wanted: readonly number[]): void {
  const all = lists.get(draft)?.all ?? [];
  for (const { key, upload, preview } of all) {
    if (!wanted.includes(key)) continue;
    upload?.abort();
    if (preview) URL.revokeObjectURL(preview);
  }
  set(draft, { all: all.filter(({ key }) => !wanted.includes(key)), note: "" });
}

export type Ready = { images: string[]; comments: ImageComment[]; keys: number[] };
/** What a message would take with it now, or why it can't go yet. */
export function readyToSend(draft: string): Ready | { problem: string } {
  const all = attachmentsOf(draft).all;
  const problem = all.some((one) => one.problem !== undefined) ? "An image could not be uploaded. Remove it, or try it again"
    : all.some((one) => !one.image) ? "Wait until the images are uploaded"
    : all.length > MOST ? `At most ${MOST} images fit in one message` : undefined;
  if (problem !== undefined) return { problem };
  return {
    images: [...new Set(all.map(({ image }) => image!.id))],
    comments: all.flatMap(({ image, comments }) => comments.map(({ x, y, width, height, text }) => ({ image: image!.id, x, y, width, height, text }))),
    keys: all.map(({ key }) => key),
  };
}
export const sayAbout = (draft: string, note: string): void => set(draft, { note });

/** Whether an image waits in any text. */
export const hasAttachments = (): boolean => [...lists.values()].some(({ all }) => all.length > 0);

export function forgetAttachments(): void {
  for (const [draft, { all }] of [...lists]) detach(draft, all.map(({ key }) => key));
}
