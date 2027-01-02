import type { Field, QuestionRow } from "@ade/client";
import { useEffect, useLayoutEffect, useRef, useState, useSyncExternalStore, type KeyboardEvent, type MouseEvent } from "react";
import { changeTyped, OWN, read, readAll, startDraft, type Draft } from "./answers.ts";
import { withoutMark } from "./approval.ts";
import { SETTLE } from "./click-guard.ts";
import { client, entry } from "./core.ts";
import { grow } from "./grow.ts";
import { showHidden } from "./hidden-characters.ts";
import { Icon } from "./icons.tsx";
import { questionDrafts } from "./kept.ts";
import { takesOwn } from "./own-answer.ts";
import { checkKeys } from "./key-check.ts";
import { useClickGuard } from "./use-click-guard.ts";

const words = (text: string) => showHidden(text).text;
const SAVED = "Don't type passwords or keys here. The answer is saved in the chat.";
const YES_NO = [{ value: "true", title: "Yes", description: "" }, { value: "false", title: "No", description: "" }];

/**
 * All words come from the agent, so they are plain text. The card never takes the focus when it appears,
 * and no click counts that was meant for what was here before.
 */
export function QuestionCard({ sessionId, row }: { sessionId: string; row: QuestionRow }) {
  const key = `${sessionId}:${row.id}`;
  const { fields } = row;
  const ready = useSyncExternalStore(client.subscribeRequests, () => client.canAnswer(sessionId));
  const sending = useSyncExternalStore(client.subscribeRequests, () => client.picked(sessionId, row.id));
  const [draft] = useState<Draft>(() => {
    return questionDrafts.get(key) ?? startDraft(fields);
  });
  // The draft outlives the card. This only says that it changed.
  const [, setTurn] = useState(0);
  const redraw = () => {
    questionDrafts.set(key, draft);
    setTurn((turn) => turn + 1);
  };
  const [problem, setProblem] = useState("");
  const card = useRef<HTMLElement>(null);
  const typing = useRef(false);
  const counts = useClickGuard(card, ".question-actions button", draft.step);
  // Choosing sends nothing, so it only has to wait when the card itself is new.
  const appeared = useRef(0);
  useLayoutEffect(() => void (appeared.current = performance.now()), []);
  const mayChoose = ({ timeStamp }: { timeStamp: number }) => timeStamp - appeared.current > SETTLE;

  const many = fields.length > 1;
  const last = draft.step >= fields.length - 1;
  const field = fields[draft.step];
  const title = (one: Field) => words(one.title || one.key);

  const go = (step: number, why = "") => {
    // Someone who goes on with Enter goes on typing. Anyone else keeps the focus on the button.
    typing.current = card.current!.contains(document.activeElement) && document.activeElement!.matches("input, textarea");
    draft.step = step;
    setProblem(why);
    redraw();
  };
  useLayoutEffect(() => {
    if (typing.current) card.current!.querySelector<HTMLElement>(".question-body :is(input:checked, input, textarea)")?.focus();
    typing.current = false;
  }, [draft.step]);

  const next = () => {
    const { problem } = field ? read(field, draft) : {};
    if (problem !== undefined) return setProblem(problem);
    if (field) draft.seen.add(field.key);
    if (!last) return go(draft.step + 1);
    const answer = readAll(fields, draft);
    if ("problem" in answer) return go(answer.step, answer.problem);
    setProblem("");
    const { content } = answer;
    const texts: string[] = [];
    changeTyped(fields, draft, content, (text) => (texts.push(text), text));
    const project = client.sessions().find((s) => s.id === sessionId)?.project ?? "";
    checkKeys(texts, { session: sessionId }, project, (clean) => client.reply(sessionId, row.id, "answered", changeTyped(fields, draft, content, clean)));
  };
  const guarded = (action: () => void) => (event: MouseEvent) => {
    if (counts(event.nativeEvent)) action();
  };
  // On a phone, the field for messages takes the own answer, and its button goes on with it.
  const takes = entry.phone && !draft.folded && ready && sending === undefined && field !== undefined && hasOwn(field);
  const take = useRef((_: string) => {});
  take.current = (text) => {
    draft.typed.set(field!.key, text);
    const picked = draft.picks.get(field!.key) ?? [];
    draft.picks.set(field!.key, field!.type === "choices" ? [...picked.filter((one) => one !== OWN), OWN] : [OWN]);
    redraw();
    next();
  };
  useEffect(() => (takes ? takesOwn({ sessionId, key: `${key}:${field.key}`, take: (text) => take.current(text) }) : undefined), [takes, key, field?.key]);
  const fold = () => {
    draft.folded = !draft.folded;
    redraw();
  };
  const message = words(row.message);
  const heading = field ? words(field.description || field.title || field.key) : message;
  const topic = field && title(field) !== heading ? title(field) : "";
  const place = many ? [`${draft.step + 1} of ${fields.length}`, topic].filter(Boolean).join(", ") : topic || "Question";
  return (
    <section ref={card} className="question-card" data-testid="question" data-row-id={row.id} aria-label="Question from the agent">
      <header>
        {entry.phone || !many ? <span className="question-place">{place}</span> : (
          <div className="question-tabs">
            {fields.map((one, step) => (
              <button key={one.key} type="button" aria-current={step === draft.step ? "step" : undefined} onClick={() => go(step)}>
                <span className="cut">{title(one)}</span>
                {step !== draft.step && draft.seen.has(one.key) && read(one, draft).value !== undefined && <Icon name="check" size={14} />}
              </button>
            ))}
          </div>
        )}
        {many && !entry.phone && <span className="question-count">{draft.step + 1} of {fields.length}</span>}
        <button type="button" className="icon-button" aria-label={draft.folded ? "Show the question" : "Fold the question"} title={draft.folded ? "Show" : "Fold"} aria-expanded={!draft.folded} onClick={fold}>
          <Icon name={draft.folded ? "right" : "down"} />
        </button>
      </header>
      {!draft.folded && (
        <>
          <div className="question-body" role="group" aria-label={heading}>
            {message !== "" && message !== heading && <p className="question-message">{message}</p>}
            <h2>{heading}{field && !field.required && <small> Optional</small>}</h2>
            {field && <Input key={field.key} field={field} draft={draft} name={key} off={sending !== undefined} mayChoose={mayChoose} changed={() => { setProblem(""); redraw(); }} next={next} />}
            <p className="form-note error" role="alert" data-testid="question-problem">{problem}</p>
          </div>
          <div className="question-actions">
            <button type="button" className="refuse" data-testid="question-decline" disabled={!ready || sending !== undefined} onClick={guarded(() => client.reply(sessionId, row.id, "declined"))}>Let the agent decide</button>
            {many && draft.step > 0 && <button type="button" className="secondary" data-testid="question-back" disabled={sending !== undefined} onClick={() => go(draft.step - 1)}>Back</button>}
            <button type="button" className="primary" data-testid="question-submit" disabled={!ready || sending !== undefined} onClick={guarded(next)}>
              {sending !== undefined ? "Sending" : last ? "Answer" : "Continue"}
            </button>
          </div>
        </>
      )}
    </section>
  );
}

/** Whether the user may answer in their own words instead of with a choice. */
const hasOwn = (field: Field): boolean => (field.type === "choice" || field.type === "choices") && field.custom !== null;

type InputProps = {
  field: Field; draft: Draft; name: string; off: boolean;
  mayChoose: (event: { timeStamp: number }) => boolean;
  changed: () => void; next: () => void;
};

/** The browser owns what is typed. The draft only remembers it, and nothing is drawn for a key. */
function Input({ field, draft, name, off, mayChoose, changed, next }: InputProps) {
  const picked = draft.picks.get(field.key) ?? [];
  const typed = (text: string) => {
    draft.typed.set(field.key, text);
  };
  const keyDown = (event: KeyboardEvent) => {
    if (entry.phone || event.key !== "Enter" || event.shiftKey || event.nativeEvent.isComposing || event.keyCode === 229) return;
    event.preventDefault();
    next();
  };
  if (field.type === "text" || field.type === "number") {
    const common = { className: "question-text", "data-testid": "question-text", "aria-label": words(field.title || field.key), defaultValue: draft.typed.get(field.key) ?? "", readOnly: off, onKeyDown: keyDown };
    return (
      <>
        {field.type === "number"
          ? <input {...common} type="text" inputMode={field.integer ? "numeric" : "decimal"} autoComplete="off" onInput={(event) => typed(event.currentTarget.value)} />
          : <textarea {...common} rows={1} spellCheck={entry.phone} autoComplete="off" onInput={(event) => { typed(event.currentTarget.value); grow(event.currentTarget); }} />}
        {field.type === "text" && <p className="form-note">{SAVED}</p>}
      </>
    );
  }

  const several = field.type === "choices";
  const options = field.type === "yes_no" ? YES_NO : field.options;
  const toggle = (value: string | typeof OWN) => {
    draft.picks.set(field.key, !several ? [value] : picked.includes(value) ? picked.filter((one) => one !== value) : [...picked, value]);
    changed();
  };
  const own = hasOwn(field);
  const typedText = (draft.typed.get(field.key) ?? "").trim();
  const choice = { type: several ? "checkbox" : "radio", name: `${name}:${field.key}`, disabled: off } as const;
  /** A key on a choice has no place on screen, so only a real click has to wait. */
  const guard = (event: MouseEvent) => {
    if (event.detail > 0 && !mayChoose(event.nativeEvent)) event.preventDefault();
  };
  return (
    <>
      {options.map(({ value, title, description }) => (
        <label key={value} className="question-option" data-testid="question-option" data-value={value} onClick={guard}>
          <input {...choice} checked={picked.includes(value)} onChange={() => toggle(value)} />
          <span>{words(withoutMark(title))}{description && <small>{words(description)}</small>}</span>
          {withoutMark(title) !== title && <small className="recommended">Recommended</small>}
        </label>
      ))}
      {own && entry.phone && typedText !== "" && (
        <label className="question-option" data-testid="question-own-chosen" onClick={guard}>
          <input {...choice} checked={picked.includes(OWN)} onChange={() => toggle(OWN)} />
          <span>{words(typedText)}<small>Your own answer</small></span>
        </label>
      )}
      {own && !entry.phone && (
        <>
          <div className="question-option own">
            <input {...choice} aria-label="My own answer" checked={picked.includes(OWN)} onClick={guard} onChange={() => toggle(OWN)} />
            <textarea
              className="question-own" data-testid="question-own" aria-label="Your own answer" placeholder="Or type your own answer" rows={1} readOnly={off} spellCheck={entry.phone}
              defaultValue={draft.typed.get(field.key) ?? ""} onKeyDown={keyDown}
              onInput={(event) => {
                const { value } = event.currentTarget;
                typed(value);
                grow(event.currentTarget);
                if ((value.trim() !== "") !== picked.includes(OWN)) toggle(OWN);
              }}
            />
          </div>
          <p className="form-note">{SAVED}</p>
        </>
      )}
    </>
  );
}
