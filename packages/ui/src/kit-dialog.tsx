import type { BackupState } from "@ade/client";
import { useEffect, useRef, useState, type FormEvent } from "react";
import { client } from "./core.ts";
import { Dialog } from "./dialog.tsx";
import { Icon, type IconName } from "./icons.tsx";
import { keysOf, newWords, permitFor, readWords } from "./kit.ts";
import { words as problemWords } from "./page.tsx";
import { keyWords } from "./server-words.ts";
import { PRIVATE } from "./value-field.tsx";
import { WordsField } from "./words-field.tsx";

// Makes the 24 words, shows them once, and asks for three of them. They are only here, until the dialog closes.

type Step = "choose" | "show" | "check" | "typed" | "end";
type Props = { state: BackupState; close: () => void; finish: (said: string, next?: BackupState) => void };

/** The server learns the public half, and that these words allow this computer. */
export async function allowWith(words: string[], computer: string): Promise<BackupState> {
  const keys = await keysOf(words);
  return client.home.setKit({ recipient: keys.recipient, signer: keys.signer, permit: await permitFor(keys, computer) });
}

const ASKED = 3;
/** Three places from 0 to 23, in their order. */
function places(): number[] {
  const all = new Set<number>();
  while (all.size < ASKED) all.add(crypto.getRandomValues(new Uint32Array(1))[0]! % 24);
  return [...all].sort((a, b) => a - b);
}

export function KitDialog({ state, close, finish }: Props) {
  const [step, setStep] = useState<Step>("choose");
  const [words, setWords] = useState<string[]>();
  const [asked, setAsked] = useState<number[]>([]);
  const [problem, setProblem] = useState("");
  const [busy, setBusy] = useState(false);
  const typed = useRef<HTMLTextAreaElement>(null);
  const form = useRef<HTMLFormElement>(null);
  const old = state.kit !== null;
  const go = (to: Step) => { setProblem(""); setStep(to); };
  useEffect(() => { if (step === "check") form.current!.querySelector("input")!.focus(); }, [step]);

  const work = (what: () => Promise<void>) => {
    if (busy) return;
    setBusy(true);
    setProblem("");
    what().catch((error: unknown) => setProblem(problemWords(error))).finally(() => setBusy(false));
  };
  const make = () => work(async () => { setWords(await newWords()); setStep("show"); });
  const save = async (words: string[]) => finish("The recovery kit is ready. Now save a backup.", await allowWith(words, state.computer));
  const check = (event: FormEvent) => {
    event.preventDefault();
    const fields = [...form.current!.querySelectorAll("input")];
    const wrong = asked.find((place, i) => fields[i]!.value.trim().toLowerCase() !== words![place]);
    if (wrong !== undefined) return setProblem(`Word ${wrong + 1} is another one. Look at what you wrote down`);
    work(() => save(words!));
  };
  const useTyped = (event: FormEvent) => {
    event.preventDefault();
    work(async () => {
      const read = await readWords(typed.current!.value);
      if ("problem" in read) return setProblem(read.problem);
      await save(read.words);
    });
  };
  const end = () => work(async () => finish("There are no more backups of this computer. Those that you have still open with their words.", await client.home.removeKit()));
  const error = <p className="dialog-error" role="alert" data-testid="kit-problem">{problem}</p>;
  const stop = () => { if (!busy) close(); };

  if (step === "show") {
    return (
      <Dialog name="kit" wide title="Write down these 24 words" about="ADE shows them only now, and can't show them again" close={stop}>
        {/* The numbers are not part of what is copied. */}
        <ol className="kit-words" data-testid="kit-words" translate="no">{words!.map((word, i) => <li key={i}>{word}</li>)}</ol>
        <ul className="facts">
          <li className="warn"><Icon name="alert" /><span>Whoever has these words and a backup has all your variables. Keep them on paper or in a password manager, and not beside the backups.</span></li>
          <li><Icon name="key" /><span>Without them nobody can open a backup, and nobody can make them again.</span></li>
          <li><Icon name="laptop" /><span>Backups of this computer have the key <b className="code-order" data-testid="kit-key">{keyWords(state.computer)}</b>. Write it down, too. When you restore one, you see the key that it has.</span></li>
        </ul>
        <div className="dialog-actions">
          <button type="button" className="refuse" onClick={stop}>Cancel</button>
          <button type="button" className="primary" data-testid="kit-written" onClick={() => { setAsked(places()); go("check"); }}>I wrote them down</button>
        </div>
      </Dialog>
    );
  }
  if (step === "check") {
    return (
      <Dialog name="kit" title="Three of your words" about="So that you know that what you wrote down is right" close={stop}>
        <form ref={form} className="variable-form" onSubmit={check} onInput={() => setProblem("")}>
          {asked.map((place) => <label key={place}>Word {place + 1}<input {...PRIVATE} type="text" className="value-field" data-testid="kit-word" data-place={place + 1} readOnly={busy} /></label>)}
          {old && <p className="form-note warning">New backups open only with these new words. Keep the old words for the old backups.</p>}
          {error}
          <div className="dialog-actions">
            <button type="button" className="secondary" data-testid="kit-again" disabled={busy} onClick={() => go("show")}>Show the words again</button>
            <button type="submit" className="primary" data-testid="kit-save" disabled={busy}>{busy ? "Saving" : "Use this kit"}</button>
          </div>
        </form>
      </Dialog>
    );
  }
  if (step === "typed") {
    return (
      <Dialog name="kit" title="Use words that you have" about="New backups of this computer open with them" close={stop}>
        <form className="variable-form" onSubmit={useTyped}>
          <WordsField field={typed} off={busy} changed={() => setProblem("")} />
          <p className="form-note">The words stay in this window. ADE's server gets a key that can only lock.{old ? " Backups from before open with the words of that time." : ""}</p>
          {error}
          <div className="dialog-actions">
            <button type="button" className="refuse" disabled={busy} onClick={close}>Cancel</button>
            <button type="submit" className="primary" data-testid="kit-save" disabled={busy}>{busy ? "Saving" : "Use this kit"}</button>
          </div>
        </form>
      </Dialog>
    );
  }
  if (step === "end") {
    return (
      <Dialog name="kit" title="Stop the backups of this computer?" about={state.repository ? "Nothing new goes to the repository" : "No more backup files can be made"} close={stop}>
        <p>Backups that you have stay where they are, and open with their words. Your other servers stop locking their variables for this kit.</p>
        {error}
        <div className="dialog-actions">
          <button type="button" className="secondary error" data-testid="kit-end-sure" disabled={busy} onClick={end}>Stop</button>
          <button type="button" className="primary" disabled={busy} onClick={close}>Keep them</button>
        </div>
      </Dialog>
    );
  }
  const choice = (testId: string, icon: IconName, title: string, about: string, pick: () => void) => (
    <button type="button" className="server-way" data-testid={testId} disabled={busy} onClick={pick}><Icon name={icon} /><span>{title}<small>{about}</small></span><Icon name="right" /></button>
  );
  return (
    <Dialog name="kit" title="Recovery kit" about="24 words that open your backups. Only you have them" close={stop}>
      <div className="server-ways">
        {choice("kit-new", "plus", "Make new words", "ADE shows them once, and you write them down", make)}
        {choice("kit-typed", "edit", "Use words that I have", "From another computer, or from before", () => go("typed"))}
        {old && choice("kit-end", "close", "Stop the backups", "Forgets the kit here, and the repository", () => go("end"))}
      </div>
      {error}
    </Dialog>
  );
}
