import type { CodeAccount, CodeRef, CodeWatch } from "@ade/client";
import { useSyncExternalStore } from "react";
import { client } from "./core.ts";

// Requests that ADE watches for a session. Only the server of this app has the accounts, so only it is asked.

type Known = { watches: CodeWatch[]; accounts: CodeAccount[] };
let known: Known = { watches: [], accounts: [] };
let turn = 0;
const listeners = new Set<() => void>();
const tell = () => listeners.forEach((listener) => listener());

async function load(): Promise<void> {
  const mine = ++turn;
  const [watches, accounts] = await Promise.all([client.home.codeWatches(), client.home.codeAccounts()]);
  if (mine !== turn) return;
  known = { watches, accounts };
  tell();
}
/** Without an answer, the last one stays. The next change or the next connection asks again. */
export const askAgain = () => void load().catch(() => {});

let stop: (() => void) | undefined;
function subscribe(listener: () => void): () => void {
  listeners.add(listener);
  stop ??= client.home.onCode(askAgain);
  return () => {
    listeners.delete(listener);
    if (listeners.size > 0) return;
    stop?.();
    stop = undefined;
  };
}

/** The accounts that can look at a request. */
export const accountsFor = ({ app, address }: CodeRef, accounts: CodeAccount[]) => accounts.filter((one) => one.kind === app && one.address === address && one.state === "ok");

export const useWatches = (): Known => useSyncExternalStore(subscribe, () => known);
