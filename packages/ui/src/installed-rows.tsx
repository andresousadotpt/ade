import { useState } from "react";
import { getNow } from "./clock.ts";
import { Icon } from "./icons.tsx";
import { change, versionWords, type Installed } from "./installed.ts";
import { words, type Row, type Section } from "./page.tsx";
import { momentWords } from "./schedule-words.ts";

// The rows that only an installed ADE has in Settings. docs/installed-app.md is the contract.

/** A button that can fail, and then says why in front of it. */
function Do({ name, busy = name, label, testId, what }: { name: string; /** While it works. */ busy?: string; label: string; testId: string; what: () => Promise<unknown> }) {
  const [working, setWorking] = useState(false);
  const [problem, setProblem] = useState("");
  const click = () => {
    setWorking(true);
    setProblem("");
    what().catch((error: unknown) => setProblem(words(error))).finally(() => setWorking(false));
  };
  return (
    <>
      {problem && <span className="status needs_you"><span role="alert">{problem}</span></span>}
      <button type="button" className="secondary" data-testid={testId} aria-label={label} disabled={working} onClick={click}>{working ? busy : name}</button>
    </>
  );
}
const onOff = (on: boolean): NonNullable<Row["state"]> => (on ? { words: "On", tone: "allowed" } : { words: "Off", tone: "info" });
const quit = <Do name="Quit ADE" label="Quit ADE" testId="quit" what={() => window.ade!.quit()} />;

export const startRows = (now: Installed | null): Row[] => (now === null || now.autostart === null ? [] : [
  {
    id: "autostart", name: "Start when you log in", words: "login boot background autostart", icon: <Icon name="clock" />, state: onOff(now.autostart),
    about: now.autostart ? "Agents and schedules can run without opening the app. Closing the window doesn't end ADE" : "Then agents and schedules can run without opening the app",
    control: <Do name={now.autostart ? "Turn off" : "Turn on"} label={now.autostart ? "Don't start ADE when you log in" : "Start ADE when you log in"} testId="autostart" what={() => change(window.ade!.setAutostart(!now.autostart))} />,
  },
  ...(now.autostart ? [{ id: "quit", name: "Quit ADE", about: "Ends the agents that work here, and starts no schedule until ADE runs again", words: "exit stop close end", icon: <Icon name="close" />, control: quit }] : []),
]);

/** An error is not in the window: the browser of the user did not open. */
const get = () => window.ade!.getVersion().then((opened) => { if (!opened) throw new Error("The browser did not open"); });

export function appSection(now: Installed | null, version: string): Section {
  const own: Row = { id: "version", name: "Version", about: "", icon: <Icon name="download" />, state: { words: version || "Unknown", tone: "info" } };
  if (now === null) return { title: "This app", rows: [own] };
  const { newer, waiting, looks } = now;
  return {
    title: "This app",
    rows: [
      {
        ...own, about: versionWords(now, version, (at) => momentWords(at, getNow())), words: "update new", ...(newer || waiting ? { state: { words: version, tone: "needs_you" } } : {}),
        ...(waiting ? { control: quit } : newer ? { control: <Do name="Get it" label={`Open the page with ADE ${newer}`} testId="get-version" what={get} /> } : {}),
      },
      ...(looks === null ? [] : [{
        id: "looking", name: "Look for new versions", words: "update check automatic", icon: <Icon name="sync" />, state: onOff(looks),
        about: "Asks GitHub once a day, without saying who you are. Nothing is installed by itself",
        control: (
          <>
            {looks && <Do name="Look now" busy="Looking" label="Look for a new version now" testId="look-now" what={() => change(window.ade!.lookNow())} />}
            <Do name={looks ? "Turn off" : "Turn on"} label={looks ? "Don't look for new versions" : "Look for new versions"} testId="looking" what={() => change(window.ade!.setLooking(!looks))} />
          </>
        ),
      } satisfies Row]),
    ],
  };
}
