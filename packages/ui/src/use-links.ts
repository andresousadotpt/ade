import type { Server, Shared } from "@ade/client";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { client } from "./core.ts";
import { linksOf, type LinkLook, type MapLink } from "./server-links.ts";

/** When a link was last used is no news that anyone sends. */
const LOOK_EVERY = 10_000;

/** The links between these servers. Each one that can be used here says itself what leads to it. */
export function useLinks(servers: Server[]): { links: MapLink[]; looks: ReadonlyMap<string, LinkLook>; loaded: boolean; reload: () => Promise<void> } {
  const [items, setItems] = useState<Shared["items"]>();
  const [looks, setLooks] = useState<ReadonlyMap<string, LinkLook>>(new Map());
  const ready = servers.filter(({ state, id }) => state === "ready" && id !== undefined).map(({ key, id }) => `${key} ${id}`).join();
  const turn = useRef(0);
  const reload = useCallback(async () => {
    const mine = ++turn.current;
    const asked = ready === "" ? [] : ready.split(",").map(async (one): Promise<[string, LinkLook] | undefined> => {
      const [key, id] = one.split(" ") as [string, string];
      const from = client.at(key);
      try {
        const [links, { waiting = [] }] = await Promise.all([from.links(), from.shared()]);
        return [id, { links, waiting }];
      } catch {
        // It may have an older version. Then what the group has written down is all that is known.
        return undefined;
      }
    });
    const [shared, ...found] = await Promise.all([client.home.shared().catch(() => undefined), ...asked]);
    if (mine !== turn.current) return;
    if (shared) setItems(shared.items ?? []);
    setLooks(new Map(found.filter((one) => one !== undefined)));
  }, [ready]);
  useEffect(() => {
    void reload();
    const stops = [client.home, ...(ready === "" ? [] : ready.split(",").map((one) => client.at(one.split(" ")[0]!)))].map((from) => from.onShared(() => void reload()));
    const timer = setInterval(() => document.visibilityState === "visible" && void reload(), LOOK_EVERY);
    return () => {
      turn.current++;
      clearInterval(timer);
      for (const stop of stops) stop();
    };
  }, [reload, ready]);
  const links = useMemo(() => linksOf(servers, items, looks), [servers, items, looks]);
  return { links, looks, loaded: items !== undefined, reload };
}
