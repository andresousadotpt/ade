import type { Tailnet } from "@ade/client";
import { useEffect, useState } from "react";
import { isMac } from "./app.ts";
import { CopyButton } from "./copy-button.tsx";
import { client } from "./core.ts";
import { Dialog } from "./dialog.tsx";
import { Icon } from "./icons.tsx";

// Before another computer is added, from the mockup 36. ADE signs in nowhere, and changes nothing in Tailscale.

const COMMAND = "sudo tailscale up";

/** What the user can change with a sign-in. Without Tailscale, something else can carry the connection. */
export const isOff = (tailnet: Tailnet | undefined): boolean => tailnet?.state === "signed-out" || tailnet?.state === "stopped";

export function TailscaleHelp({ state, go, close }: { state: Tailnet["state"]; /** On to what the user wanted. */ go: () => void; close: () => void }) {
  const [now, setNow] = useState(state);
  const [looking, setLooking] = useState(false);
  const [failed, setFailed] = useState(false);
  const look = () => {
    setLooking(true);
    client.home.tailnet().then((next) => { if (next.state === "ready") go(); else setNow(next.state); }, () => {}).finally(() => setLooking(false));
  };
  // The user comes back from there.
  useEffect(() => {
    window.addEventListener("focus", look);
    return () => window.removeEventListener("focus", look);
  }, []);
  const out = now !== "stopped";
  const open = () => { setFailed(false); window.ade!.openTailscale().then((opened) => setFailed(!opened), () => setFailed(true)); };
  return (
    <Dialog name="tailscale-help" title={out ? "Sign in to Tailscale" : "Turn on Tailscale"} about="Your computers use it to reach each other" close={close}>
      <ul className="facts">
        <li className="warn"><Icon name="alert" /><span data-testid="tailscale-now">Tailscale is installed, but {out ? "signed out" : "off"}.</span></li>
        <li><Icon name="lock" /><span>Use the same Tailscale account on all your devices.</span></li>
      </ul>
      {!isMac && <div className="terminal-line"><code className="copy-path" data-testid="tailscale-command">{COMMAND}</code><CopyButton text={COMMAND} label="Copy the command" testId="tailscale-copy">Copy</CopyButton></div>}
      {failed && <p className="dialog-error" role="alert">Tailscale could not be opened.</p>}
      <div className="dialog-actions">
        <button type="button" className="refuse" data-testid="tailscale-not-now" onClick={go}>Not now</button>
        <button type="button" className={isMac ? "secondary" : "primary"} data-testid="tailscale-look" disabled={looking} onClick={look}>{looking ? "Looking" : "Look again"}</button>
        {isMac && <button type="button" className="primary" data-testid="tailscale-open" onClick={open}>Open Tailscale</button>}
      </div>
    </Dialog>
  );
}
