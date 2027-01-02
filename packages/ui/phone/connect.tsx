import { useEffect, useRef, useState, type FormEvent } from "react";
import { change, computer, connect } from "./app.ts";

const LENGTH = 6;
const LONGEST_NAME = 40;
/** What a code can have. People also type spaces and dashes. */
export const readCode = (text: string): string => text.toUpperCase().replace(/[^A-Z0-9]/g, "").slice(0, LENGTH);

/** iPhone only: an app on the Home Screen has its own storage there, so connecting in the tab would not help it. */
export function HomeScreenFirst() {
  return (
    <section className="first" data-testid="home-screen">
      <h1>Add ADE to your Home Screen</h1>
      <p>Then it opens like an app, and can tell you when an agent needs you. Connect there, not here.</p>
      <ol>
        <li>Tap Share. It can be behind the ••• button</li>
        <li>Choose Add to Home Screen</li>
        <li>Open ADE from your Home Screen</li>
      </ol>
      <div className="bottom">
        <button type="button" className="quiet-button" data-testid="stay-in-tab" onClick={() => change({ step: "code" })}>Connect in this tab instead</button>
      </div>
    </section>
  );
}

const kind = () => (/iPhone/.test(navigator.userAgent) ? "iPhone" : /iPad/.test(navigator.userAgent) ? "iPad" : /Android/.test(navigator.userAgent) ? "Android phone" : "Phone");
type Hints = { getHighEntropyValues: (names: string[]) => Promise<{ model?: string }> };

export function CodeScreen({ removed }: { removed: boolean }) {
  const [code, setCode] = useState("");
  const [name, setName] = useState(kind);
  const [named, setNamed] = useState(false);
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState("");
  const field = useRef<HTMLInputElement>(null);

  // Chromium browsers on Android know the model, such as "Pixel 9".
  useEffect(() => {
    const hints = (navigator as { userAgentData?: Hints }).userAgentData;
    hints?.getHighEntropyValues(["model"]).then(({ model }) => { if (model && !named) setName(model.slice(0, LONGEST_NAME)); }, () => {});
  }, []);

  const typed = (input: HTMLInputElement) => {
    const next = readCode(input.value);
    // Only then: changing a field while the keyboard suggests words would double the letters.
    if (input.value.length > LENGTH + 2) input.value = next;
    setCode(next);
    setProblem("");
  };
  const ready = code.length === LENGTH && name.trim() !== "" && !busy;
  const submit = (event: FormEvent) => {
    event.preventDefault();
    if (!ready) return;
    setBusy(true);
    void connect(code, name.trim()).then((words) => {
      if (words === undefined) return;
      setBusy(false);
      setProblem(words);
      setCode("");
      field.current!.value = "";
      field.current!.focus();
    });
  };
  return (
    <form className="first" data-testid="code-screen" onSubmit={submit}>
      <h1>Connect to {computer}</h1>
      {removed && <p className="status info" role="status" data-testid="removed">This phone was removed. Its saved sessions are deleted.</p>}
      <p>Type the code shown on your computer. Open Phones in ADE to see one.</p>
      <div className="code">
        {Array.from({ length: LENGTH }, (_, i) => (
          <span key={i} aria-hidden className={i === Math.min(code.length, LENGTH - 1) ? "next" : ""}>{code[i]}</span>
        ))}
        <input
          ref={field} data-testid="code" aria-label="Code" type="text" inputMode="text" autoCapitalize="characters" autoComplete="off" autoCorrect="off"
          spellCheck={false} enterKeyHint="go" readOnly={busy} onInput={(event) => typed(event.currentTarget)}
        />
      </div>
      <p className="problem" role="alert" data-testid="code-problem">{problem}</p>
      <label>
        <span>Name of this phone</span>
        <input
          data-testid="phone-name" type="text" maxLength={LONGEST_NAME} autoComplete="off" spellCheck={false} enterKeyHint="go" readOnly={busy}
          value={name} onChange={(event) => { setNamed(true); setName(event.target.value); }}
        />
      </label>
      <p className="form-note">This phone follows and guides your agents. No agents run on it.</p>
      <div className="bottom">
        <button type="submit" className="primary" data-testid="connect" disabled={!ready}>{busy ? "Connecting" : "Connect"}</button>
      </div>
    </form>
  );
}
