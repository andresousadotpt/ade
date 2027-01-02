import type { About, Server } from "@ade/client";
import { useEffect, useState } from "react";
import { client } from "./core.ts";

const LOOK_EVERY = 5_000;
export type Look = { about: About; /** There and back, without the work on the server. */ ms: number };
/** What these servers say about themselves, again and again while the page is open. None waits for another. */
export function useLooks(servers: Server[]): ReadonlyMap<string, Look> {
  const [looks, setLooks] = useState<ReadonlyMap<string, Look>>(new Map());
  const ready = servers.filter(({ state }) => state === "ready").map(({ key }) => key);
  useEffect(() => {
    let on = true;
    const timers = new Map<string, ReturnType<typeof setTimeout>>();
    const look = async (key: string) => {
      const from = client.server(key);
      if (!from?.isConnected()) return;
      const began = performance.now();
      try {
        // Nobody reads it while the window is hidden.
        const about = document.visibilityState === "visible" ? await from.about() : undefined;
        const ms = performance.now() - began - (about?.tookMs ?? 0);
        if (on && about) setLooks((old) => new Map(old).set(key, { about, ms: Math.max(0, ms) }));
      } catch (error) {
        console.warn("about", error instanceof Error ? error.message : "");
      }
      if (on) timers.set(key, setTimeout(() => void look(key), LOOK_EVERY));
    };
    for (const key of ready) void look(key);
    return () => {
      on = false;
      for (const timer of timers.values()) clearTimeout(timer);
    };
  }, [ready.join()]);
  return looks;
}
