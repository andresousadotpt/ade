import type { ProjectCommands } from "@ade/client";
import { useEffect, useState, useSyncExternalStore } from "react";
import { client } from "./core.ts";
import { words } from "./page.tsx";

// Every list of commands on screen asks again after a change in the dialog.
let turn = 0;
const listeners = new Set<() => void>();
const subscribe = (listener: () => void) => {
  listeners.add(listener);
  return () => void listeners.delete(listener);
};
export function commandsChanged(): void {
  turn++;
  for (const listener of listeners) listener();
}

/** The commands of a project on this server. Nothing is asked without `of`. */
export function useCommands(server: string, of: { folder: string } | { session: string } | undefined): { known?: ProjectCommands; problem?: string } {
  const now = useSyncExternalStore(subscribe, () => turn);
  const place = of && JSON.stringify([server, of]);
  const [found, setFound] = useState<{ place: string; known?: ProjectCommands; problem?: string }>();
  useEffect(() => {
    if (place === undefined) return;
    let on = true;
    client.at(server).commandsOf(of!).then((known) => on && setFound({ place, known }), (error: unknown) => on && setFound({ place, problem: tooOld(error) ? "ADE on this server is too old for commands. Update it first" : words(error) }));
    return () => void (on = false);
  }, [place, now]);
  return found && found.place === place ? found : {};
}
const tooOld = (error: unknown) => [404, 405].includes((error as { status?: number }).status!);
