import type { BackupState } from "@ade/client";
import { useEffect, useState, useSyncExternalStore } from "react";
import { openAdd, openServers } from "./app.ts";
import { client } from "./core.ts";
import { onlyHere } from "./cut-off-words.ts";
import { Icon } from "./icons.tsx";
import { keptSetting } from "./kept-setting.ts";

// Says that losing this computer loses the settings, from the mockup 36. docs/removing.md is the contract.

const dismissed = keptSetting<boolean>("ade:one-server", (saved) => saved === "no", (no) => (no ? "no" : ""));

export function OneServerCard() {
  const shared = useSyncExternalStore(client.subscribeShared, client.shared);
  const isDismissed = useSyncExternalStore(dismissed.subscribe, dismissed.get);
  const [backup, setBackup] = useState<BackupState>();
  useEffect(() => {
    if (isDismissed) return;
    let on = true;
    // An older server has no backups, and then there is nothing to offer.
    const load = () => void client.home.backup().then((next) => on && setBackup(next), () => {});
    load();
    const stop = client.home.onShared(load);
    return () => { on = false; stop(); };
  }, [isDismissed]);
  if (isDismissed || !onlyHere(shared, backup)) return null;
  const row = (icon: "servers" | "file", title: string, about: string, button: string, testId: string, go: () => void) => (
    <li className="setting">
      <span className="setting-icon"><Icon name={icon} /></span>
      <div><p>{title}</p><p className="setting-about">{about}</p></div>
      <button type="button" className="secondary" data-testid={testId} aria-label={`${button}: ${title}`} onClick={go}>{button}</button>
    </li>
  );
  return (
    <section className="one-server" data-testid="one-server">
      <h2>You have one server</h2>
      <p className="form-note">If you lose it, you lose your settings</p>
      <ul className="settings-rows">
        {row("servers", "Add a second server", "Keeps a full copy", "Add", "one-server-add", () => openAdd("choose"))}
        {row("file", "Make a backup", "An encrypted file, or Git", "Set up", "one-server-backup", () => openServers("shared"))}
      </ul>
      <div className="dialog-actions"><button type="button" className="quiet-button" data-testid="one-server-not-now" onClick={() => dismissed.set(true)}>Not now</button></div>
    </section>
  );
}
