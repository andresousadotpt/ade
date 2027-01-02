import type { MarketApp } from "@ade/client";
import { useEffect, useRef, useState } from "react";
import { AgentIcon } from "./agent-icon.tsx";
import { client } from "./core.ts";
import { letterOf } from "./tool-words.ts";

// The logos of apps. ADE comes with those of the apps that it has chosen: they are trademarks of their owners. An app
// that a search found has the picture of its publisher, which the server gets when the row is on the screen.

const FILES = import.meta.glob<string>("./logos/*.webp", { eager: true, query: "?url", import: "default" });
/** Requests at once. A site can be slow, and the browser has only six connections for everything that the app asks. */
const AT_ONCE = 2;
type Found = { app: string; url?: string; state: "waits" | "asked" | "done"; /** The rows on the screen that need it. */ rows: Set<(url: string) => void> };
/** By the publisher, for as long as the app runs. */
const found = new Map<string, Found>();
let asking = 0;

function askNext() {
  for (const [publisher, one] of found) {
    if (asking >= AT_ONCE) return;
    if (one.state !== "waits") continue;
    one.state = "asked";
    asking++;
    void client.home.marketLogo(one.app).then((picture) => {
      one.state = "done";
      if (!picture) return;
      const url = (one.url = URL.createObjectURL(picture));
      for (const show of one.rows) show(url);
    }, () => {
      // Nothing is known. The next row that needs it asks again, and the server knows how long to wait for a site.
      found.delete(publisher);
    }).finally(() => {
      asking--;
      askNext();
    });
  }
}

/** Gives the picture to a row that is on the screen now. What comes back ends that. */
function want({ id, publisher }: MarketApp, show: (url: string) => void): () => void {
  let one = found.get(publisher);
  if (!one) found.set(publisher, one = { app: id, state: "waits", rows: new Set() });
  if (one.url !== undefined) show(one.url);
  const { rows } = one;
  rows.add(show);
  askNext();
  return () => {
    rows.delete(show);
    // Nobody looks at it any more, so others go first.
    if (rows.size === 0 && found.get(publisher)?.state === "waits") found.delete(publisher);
  };
}

/** A picture would only help somebody who uses the name of another one. */
const hasPicture = ({ looksLike, hidden }: MarketApp) => looksLike === null && !hidden;

const Letter = ({ name }: { name: string }) => <span className="app-icon letter" aria-hidden="true">{letterOf(name)}</span>;

function FoundLogo({ name, app }: { name: string; app: MarketApp }) {
  const place = useRef<HTMLSpanElement>(null);
  const [url, setUrl] = useState(found.get(app.publisher)?.url);
  const [failed, setFailed] = useState(false);
  useEffect(() => {
    if (url !== undefined) return;
    let leave: (() => void) | undefined;
    const watch = new IntersectionObserver((seen) => {
      const isSeen = seen.at(-1)!.isIntersecting;
      if (isSeen) leave ??= want(app, setUrl);
      else {
        leave?.();
        leave = undefined;
      }
    });
    watch.observe(place.current!);
    return () => {
      leave?.();
      watch.disconnect();
    };
  }, [app.publisher]);
  return <span ref={place} className="app-logo">{url === undefined || failed ? <Letter name={name} /> : <img className="app-icon" src={url} alt="" draggable={false} data-logo={app.publisher} onError={() => setFailed(true)} />}</span>;
}

/** `name`: for the letter, when there is no logo. `app`: what the registry says about it. */
export function AppLogo({ name, app }: { name: string; app: MarketApp | undefined }) {
  const file = app?.pick && FILES[`./logos/${app.pick.logo}.webp`];
  if (file) return <img className="app-icon shipped" src={file} alt="" draggable={false} data-logo={app.pick!.logo} />;
  return app && !app.pick && hasPicture(app) ? <FoundLogo key={app.publisher} name={name} app={app} /> : <Letter name={name} />;
}

/** An agent, as large as the logo of an app. */
export const AgentPicture = ({ name, icon }: { name: string; icon: string | null | undefined }) => <span className={`app-icon agent-picture${icon ? " drawn" : ""}`} aria-hidden="true">{icon ? <AgentIcon name={name} icon={icon} size={22} /> : letterOf(name)}</span>;
