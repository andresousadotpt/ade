import type { Endpoint, Image } from "./protocol.ts";

export type Upload = { name: string; signal?: AbortSignal; /** From 0 to 1. */ progress?: (part: number) => void };

const LOST = "The connection was lost";

/** Sends the file of an image. Only XMLHttpRequest can say how far it is. Throws an error whose message can be shown. */
export function uploadImage({ url, token }: Endpoint, file: Blob, { name, signal, progress }: Upload): Promise<Image> {
  return new Promise((resolve, reject) => {
    const request = new XMLHttpRequest();
    request.open("POST", `${url}/images?name=${encodeURIComponent(name)}`);
    request.responseType = "json";
    if (token !== undefined) request.setRequestHeader("Authorization", `Bearer ${token}`);
    if (progress) request.upload.onprogress = ({ loaded, total }) => progress(total > 0 ? loaded / total : 0);
    request.onload = () => {
      const body = request.response as { image?: Image; error?: string } | null;
      if (request.status < 300 && body?.image) resolve(body.image);
      else reject(new Error(body?.error || `The server answered with an error (${request.status})`));
    };
    request.onerror = request.ontimeout = () => reject(new Error(LOST));
    request.onabort = () => reject(new DOMException("Aborted", "AbortError"));
    signal?.addEventListener("abort", () => request.abort(), { once: true });
    if (signal?.aborted) return request.abort();
    request.send(file);
  });
}
