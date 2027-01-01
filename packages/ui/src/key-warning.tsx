import type { Place } from "@ade/client";
import { useRef, useState, useSyncExternalStore, type FormEvent } from "react";
import { client } from "./core.ts";
import { Dialog } from "./dialog.tsx";
import { Doubts } from "./doubts.tsx";
import { Icon } from "./icons.tsx";
import { AS_IT_IS, getKeyQuestion, subscribeKeyQuestion, type KeyQuestion } from "./key-check.ts";
import { PlaceMenu } from "./place-menu.tsx";
import { PRIVATE } from "./value-field.tsx";
import { doubts, nameProblem, valueProblem } from "./variables.ts";

/** Asks what to do with the keys in a message. It never shows a part of one. */
export function KeyWarning() {
  const question = useSyncExternalStore(subscribeKeyQuestion, getKeyQuestion);
  return question ? <Ask question={question} /> : null;
}

function Ask({ question: { found, place: to, server, project, send, back } }: { question: KeyQuestion }) {
  const [place, setPlace] = useState<Place>({ allProjects: false, environment: "development" });
  const [problem, setProblem] = useState("");
  const [busy, setBusy] = useState(false);
  const form = useRef<HTMLFormElement>(null);
  const many = found.length > 1;
  const live = found.flatMap(({ value }) => doubts(value, "secret")).find(({ id }) => id === "live");

  const save = async (event: FormEvent) => {
    event.preventDefault();
    if (busy) return;
    const fields = [...form.current!.querySelectorAll("input")];
    const names = new Map<string, string>();
    for (const [i, { value }] of found.entries()) {
      const name = fields[i]!.value.trim();
      const wrong = nameProblem(name) ?? ([...names.values()].includes(name) ? "Two keys can't have the same name" : valueProblem(value));
      if (wrong !== undefined) {
        setProblem(wrong);
        return fields[i]!.focus();
      }
      names.set(value, name);
    }
    setProblem("");
    setBusy(true);
    try {
      await client.at(server).saveFound({ in: to, secrets: [...names].map(([value, name]) => ({ name, value })), ...place });
    } catch (error) {
      setBusy(false);
      return setProblem(error instanceof TypeError ? "The server did not answer" : (error as Error).message);
    }
    send(names);
  };
  return (
    <Dialog name="key-warning" title={`This message seems to hold ${many ? `${found.length} keys` : "a key"}`} about={`The agent and its provider would see ${many ? "them" : "it"}, and the chat keeps ${many ? "them" : "it"}`} close={() => { if (!busy) back(); }}>
      <form ref={form} className="key-form" onSubmit={(event) => void save(event)}>
        <ul className="found-keys">
          {found.map(({ service, name }, i) => (
            <li key={i} data-testid="key-found">
              <Icon name="key" />
              <span>{service}</span>
              <input {...PRIVATE} type="text" className="value-field" data-testid="key-name" aria-label={`Name for the key: ${service}`} maxLength={200} defaultValue={name} readOnly={busy} onInput={() => setProblem("")} />
            </li>
          ))}
        </ul>
        <div><PlaceMenu testId="key-place" project={project} environment="development" place={place} change={setPlace} disabled={busy} /></div>
        {live && <Doubts doubts={[live]} />}
        <p className="form-note">Saved as a secret, only {many ? "the names go" : "the name goes"} into the message. Commands that you approve can use the {many ? "values" : "value"}. ADE can miss keys, so look at what you send.</p>
        <p className="form-note error" role="alert" data-testid="key-problem">{problem}</p>
        <div className="dialog-actions">
          <button type="button" className="refuse apart" data-testid="key-back" disabled={busy} onClick={back}>Go back</button>
          <button type="button" className="secondary" data-testid="key-send" disabled={busy} onClick={() => send(AS_IT_IS)}>Send as it is</button>
          <button type="submit" className="primary" data-testid="key-save" disabled={busy}>{busy ? "Saving" : many ? "Save as secrets" : "Save as a secret"}</button>
        </div>
      </form>
    </Dialog>
  );
}
