import type { MarketApp, ToolApp } from "@ade/client";
import { useSyncExternalStore } from "react";
import { AppLogo } from "./app-logo.tsx";
import { client } from "./core.ts";
import { entryFinder } from "./market-words.ts";

// The logo of a connected app in the lines of the chat. What the servers and the saved list of the Marketplace say about
// it is asked once, and again when something changed.

type Known = { apps: ToolApp[]; stop: () => void };
/** By the key of the server. */
const known = new Map<string, Known>();
let market: MarketApp[] | undefined;
let find: ((place: ToolApp["place"]) => MarketApp | undefined) | undefined;
let version = 0;
const listeners = new Set<() => void>();
const subscribe = (listener: () => void) => {
  listeners.add(listener);
  return () => void listeners.delete(listener);
};
const changed = () => {
  version++;
  for (const listener of listeners) listener();
};

/** A server that was left and joined again is another one. */
client.subscribeServers(() => {
  const now = new Set(client.servers().map(({ key }) => key));
  for (const [key, one] of known) if (!now.has(key)) { one.stop(); known.delete(key); }
});

function wantMarket(): void {
  if (market) return;
  market = [];
  client.home.marketApps().then(({ apps }) => { find = entryFinder((market = apps)); changed(); }, () => { market = undefined; });
}
/** Whether the Marketplace has this address. Then everybody knows it, and no key is in it. */
export async function publicAddresses(): Promise<(url: string) => boolean> {
  const { apps } = await client.home.marketApps();
  const entry = entryFinder(apps);
  return (url) => entry({ url }) !== undefined;
}
function want(key: string): void {
  wantMarket();
  if (known.has(key)) return;
  const one: Known = { apps: [], stop: () => {} };
  known.set(key, one);
  const load = () => client.at(key).toolApps().then(({ apps }) => { one.apps = apps; changed(); }, () => { one.stop(); known.delete(key); });
  one.stop = client.at(key).onTools(() => void load());
  void load();
}

export function ToolLogo({ server, account, name }: { server: string; account: string; name: string }) {
  useSyncExternalStore(subscribe, () => version);
  want(server);
  const app = known.get(server)?.apps.find(({ accounts }) => accounts.some(({ id }) => id === account));
  return <AppLogo name={name} app={app && find?.(app.place)} />;
}

/** The same for an app of a server that nobody can ask any more. `url`: its address, if it has one. */
export function PlaceLogo({ url, name }: { url: string | null; name: string }) {
  useSyncExternalStore(subscribe, () => version);
  wantMarket();
  return <AppLogo name={name} app={url === null ? undefined : find?.({ url })} />;
}
