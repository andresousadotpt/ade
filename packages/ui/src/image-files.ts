// Which files can go with a message.

const LARGEST = 10 * 1024 * 1024;
export const TYPES = ["image/png", "image/jpeg", "image/gif", "image/webp"];

/** Why a file can't be attached. The server looks into the file itself, and has the last word. */
export function refusal({ name, type, size }: Pick<File, "name" | "type" | "size">): string | undefined {
  if (!TYPES.includes(type)) return `${name || "This file"} is not a PNG, JPEG, GIF or WebP image`;
  if (size > LARGEST) return `${name || "This image"} is larger than 10 MB`;
  return undefined;
}

/** The files in a paste. Text that comes with a picture of itself stays text. Files can come with their names as text. */
export function imagesIn(data: Pick<DataTransfer, "files" | "getData">): File[] {
  const files = [...data.files];
  const text = data.getData("text/plain").trim();
  return text === "" || files.every(({ name }) => text.includes(name)) ? files : [];
}
