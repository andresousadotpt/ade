import { useState } from "react";
import { Icon } from "../src/icons.tsx";
import { change, computer } from "./app.ts";
import { notices, offered, turnOff, turnOn } from "./notifications.ts";

// The two places where the user turns notifications on.

/** After the code. It shows how one looks, and that it says little. */
export function NotifyScreen() {
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState("");
  const next = () => {
    offered();
    change({ step: "app" });
  };
  const on = () => {
    setBusy(true);
    void turnOn().then((words) => {
      setBusy(false);
      if (words === undefined) next();
      else setProblem(words);
    });
  };
  return (
    <section className="first" data-testid="notify-screen">
      <h1>You're connected</h1>
      <p>Get a notification when an agent needs you or is done?</p>
      <div className="example" aria-hidden>
        <Icon name="bell" size={20} />
        <div><strong>acme-api on {computer}</strong><p>Claude Code needs your approval</p></div>
      </div>
      <p className="form-note">It never says what a session is about. The push service of your browser sees when one comes, and can't read it.</p>
      <p className="problem" role="alert" data-testid="notify-problem">{problem}</p>
      <div className="bottom">
        <button type="button" className="primary with-icon" data-testid="notify-on" disabled={busy} onClick={on}><Icon name="bell" />{busy ? "Turning on" : "Turn on notifications"}</button>
        <button type="button" className="quiet-button" data-testid="notify-later" onClick={next}>{problem ? "Go on without" : "Not now"}</button>
      </div>
    </section>
  );
}

const WORDS = {
  no: "This browser has no notifications",
  "home-screen": "On an iPhone, they work only when you open ADE from the Home Screen",
  blocked: "Your browser blocks them. You can change that in its settings",
  off: "Off. They tell you when an agent needs you or is done",
  on: "On. They tell you when an agent needs you or is done",
} as const;

/** In the menu. */
export function NotifyRow() {
  const [state, setState] = useState(notices);
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState("");
  const turn = () => {
    setBusy(true);
    setProblem("");
    void (state === "on" ? turnOff() : turnOn()).then((words) => {
      setBusy(false);
      setState(notices());
      setProblem(words ?? "");
    });
  };
  return (
    <div className="notify-row">
      <Icon name="bell" />
      <div><strong>Notifications</strong><p data-testid="notify-state">{problem || WORDS[state]}</p></div>
      {(state === "on" || state === "off") && <button type="button" className="secondary" data-testid="notify-turn" disabled={busy} onClick={turn}>{state === "on" ? "Turn off" : "Turn on"}</button>}
    </div>
  );
}
