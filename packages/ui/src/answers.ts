import type { Content, Field } from "@ade/client";

// Questions from an agent: what the user picked and typed, and whether it can be sent. The server checks it again.

/** The choice "my own answer". No agent can send this value, because it is not a string. */
export const OWN = Symbol("own");
export type Draft = {
  step: number;
  /** Fields that the user went past. */
  seen: Set<string>;
  picks: Map<string, (string | typeof OWN)[]>;
  typed: Map<string, string>;
  folded: boolean;
};

export function startDraft(fields: Field[]): Draft {
  const draft: Draft = { step: 0, seen: new Set(), picks: new Map(), typed: new Map(), folded: false };
  for (const field of fields) {
    if (field.default === null) continue;
    if (field.type === "choices") draft.picks.set(field.key, field.default);
    else if (field.type === "choice" || field.type === "yes_no") draft.picks.set(field.key, [String(field.default)]);
    else draft.typed.set(field.key, String(field.default));
  }
  return draft;
}

export type Answer = { value?: Content[string]; problem?: string };

/** The answer to one field, or what is wrong with it. Without both, an optional field is empty. */
export function read(field: Field, { picks, typed }: Draft): Answer {
  const text = (typed.get(field.key) ?? "").trim();
  const picked = picks.get(field.key) ?? [];
  const values = picked.map((pick) => (pick === OWN ? text : pick));
  if (picked.includes(OWN) && text === "") return { problem: "Type your answer" };
  switch (field.type) {
    case "text":
      if (text === "") return field.required ? { problem: "Type an answer" } : {};
      return field.maxLength !== null && [...text].length > field.maxLength ? { problem: `Use at most ${field.maxLength} characters` } : { value: text };
    case "number": {
      if (text === "") return field.required ? { problem: "Type a number" } : {};
      const value = Number(text.replace(",", "."));
      if (!Number.isFinite(value)) return { problem: "Type a number" };
      if (field.integer && !Number.isSafeInteger(value)) return { problem: "Type a whole number" };
      if (field.min !== null && value < field.min) return { problem: `The smallest number is ${field.min}` };
      return field.max !== null && value > field.max ? { problem: `The largest number is ${field.max}` } : { value };
    }
    case "yes_no":
      return values.length > 0 ? { value: values[0] === "true" } : field.required ? { problem: "Choose one" } : {};
    case "choice":
      return values.length > 0 ? { value: values[0]! } : field.required ? { problem: "Choose one" } : {};
    case "choices": {
      const least = Math.max(field.min ?? 0, field.required ? 1 : 0);
      if (values.length === 0 && !field.required) return {};
      if (values.length < least) return { problem: `Choose at least ${least}` };
      return field.max !== null && values.length > field.max ? { problem: `Choose at most ${field.max}` } : { value: values };
    }
  }
}

/** Everything together, or the first field with a problem. */
export function readAll(fields: Field[], draft: Draft): { content: Content } | { step: number; problem: string } {
  const answers: [string, Content[string]][] = [];
  for (const [step, field] of fields.entries()) {
    const { value, problem } = read(field, draft);
    if (problem !== undefined) return { step, problem };
    if (value !== undefined) answers.push([field.key, value]);
  }
  return { content: Object.fromEntries(answers) };
}

/** Changes what the user typed in an answer, and not the choices of the agent. */
export function changeTyped(fields: Field[], { picks, typed }: Draft, content: Content, change: (text: string) => string): Content {
  const next = { ...content };
  for (const { key, type } of fields) {
    const value = next[key];
    const own = (picks.get(key) ?? []).indexOf(OWN);
    if (value === undefined || !typed.has(key) || (type !== "text" && own < 0)) continue;
    if (typeof value === "string") next[key] = change(value);
    else if (Array.isArray(value)) next[key] = value.map((one, i) => (i === own ? change(one) : one));
  }
  return next;
}

/** What the chat shows afterwards, in the words of the choices. */
export function answerWords(field: Field, value: Content[string] | undefined): string {
  if (value === undefined) return "No answer";
  if (typeof value === "boolean") return value ? "Yes" : "No";
  const options = field.type === "choice" || field.type === "choices" ? field.options : [];
  return [value].flat().map((item) => options.find((option) => option.value === item)?.title ?? String(item)).join(", ");
}
