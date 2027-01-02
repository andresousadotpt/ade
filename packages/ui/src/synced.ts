import type { Shared } from "@ade/client";
import { useState, useSyncExternalStore } from "react";
import { nameWithKey } from "./backup-names.ts";
import { client } from "./core.ts";
import { shown, words } from "./page.tsx";
import { PERSONAL } from "./personal.ts";
import { shareColours } from "./project-colours.ts";
import { readSharedColours, settingOf } from "./shared-values.ts";
import { Sync } from "./sync.ts";

// What this computer takes from the settings of the group.

export const sync = new Sync(PERSONAL, {
  item: (name) => settingOf(client.shared()?.items, `app/${name}`),
  known: () => client.shared()?.items !== undefined,
  save: (name, content) => client.home.setShared(`app/${name}`, content),
}, localStorage);

export function startSync(): void {
  const look = () => {
    shareColours(readSharedColours(settingOf(client.shared()?.items, "project-colours")?.content));
    sync.look();
  };
  client.subscribeShared(look);
}

/** What the group has written down. Undefined until this computer's server has said it. */
export const useSharedItems = (): Shared["items"] => useSyncExternalStore(client.subscribeShared, () => client.shared()?.items);
/** The content of one shared setting, as somebody wrote it. */
export const useSetting = (name: string): unknown => settingOf(useSharedItems(), name)?.content;
export const useSyncedNames = (): readonly string[] => useSyncExternalStore(sync.subscribe, sync.on);

/** The name of a computer of the group, with its key when that is needed to tell it from others. */
export function machineName(id: string): string {
  const shared = client.shared();
  if (id === shared?.me) return shown(client.self().name);
  const all = [...(shared?.machines ?? []), ...(shared?.removed ?? [])];
  const machine = all.find((one) => one.id === id);
  return shown(machine ? nameWithKey(id, machine.name, all) : nameWithKey(id, "A computer that left", all));
}

/** Saves a shared setting, and says what went wrong. */
export function useSave(): { busy: boolean; problem: string; save: (name: string, content: unknown, then?: () => void) => void } {
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState("");
  return {
    busy, problem,
    save: (name, content, then) => {
      setBusy(true);
      setProblem("");
      client.home.setShared(name, content).then(() => client.loadServers()).then(then, (error: unknown) => setProblem(words(error))).finally(() => setBusy(false));
    },
  };
}
