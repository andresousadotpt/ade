import { useSyncExternalStore } from "react";
import type { Shell } from "./bench.ts";

// What this computer does, and how far the first run is. The shell keeps it. docs/first-run.md is the contract.

export type Setup = ReturnType<Shell["setup"]>;
export type Role = NonNullable<Setup["role"]>;

/** A phone talks to a server, and has no role of its own. */
const read = (): Setup => window.ade?.setup() ?? { role: "server", step: "done", fixed: true };
let setup = read();
const listeners = new Set<() => void>();

export const getSetup = (): Setup => setup;
export const subscribeSetup = (listener: () => void): (() => void) => {
  listeners.add(listener);
  return () => void listeners.delete(listener);
};
export const useSetup = (): Setup => useSyncExternalStore(subscribeSetup, getSetup);
/** Until the user has chosen, agents don't run here. */
export const runsHere = ({ role }: Setup = setup): boolean => role === "server";

/** Says what is true in the shell, also after an error: the choice is on the disk before the server starts again. */
async function change(what: () => Promise<void>): Promise<void> {
  try {
    await what();
  } finally {
    setup = read();
    for (const listener of listeners) listener();
  }
}
export const saveStep = (step: Setup["step"]): Promise<void> => change(() => window.ade!.setStep(step));
/** Ends when the server runs in its new role. After the first choice, the next screen comes. */
export const saveRole = (role: Role): Promise<void> => change(async () => {
  await window.ade!.setRole(role);
  if (setup.step === "role") await window.ade!.setStep("start");
});
