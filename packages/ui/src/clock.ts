import { useSyncExternalStore } from "react";
import { client } from "./core.ts";

const MINUTE = 60_000;

// The time for ages such as "2m". It moves once a minute, together with the rest of a frame.

let now = Date.now();
let timer: ReturnType<typeof setTimeout> | undefined;
const listeners = new Set<() => void>();

client.onFrame(() => {
  if (listeners.size === 0 || Date.now() - now < MINUTE) return;
  now = Date.now();
  for (const listener of listeners) listener();
});

const later = () => {
  timer = setTimeout(() => {
    client.requestFrame();
    later();
  }, MINUTE);
};

export const getNow = (): number => now;
export function subscribeNow(listener: () => void): () => void {
  if (listeners.size === 0) {
    now = Date.now();
    later();
  }
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
    if (listeners.size === 0) clearTimeout(timer);
  };
}
export const useNow = (): number => useSyncExternalStore(subscribeNow, getNow);
