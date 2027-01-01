import type { AgentOption } from "@ade/client";
import { useState, type KeyboardEvent, type ReactNode } from "react";
import { showHidden } from "./hidden-characters.ts";
import { Icon } from "./icons.tsx";
import { Menu } from "./menu.tsx";

/** With more choices than this, there is a search. */
const MANY = 10;

const words = (text: string) => showHidden(text).text;
const current = (option: AgentOption) => option.choices.find(({ value }) => value === option.value)?.name ?? option.value;

/** The model, and how hard it thinks. All names are the agent's own. */
export function ModelMenu({ options, model, icon, disabled, pick }: {
  options: AgentOption[]; model?: string | null; icon?: ReactNode; disabled?: boolean; pick: (optionId: string, value: string) => void;
}) {
  const chosen = options.length > 0 ? options.map((option) => words(current(option))).join(", ") : words(model ?? "");
  return (
    <Menu testId="model" disabled={disabled || options.length === 0} button={<>{icon}<span className="cut">{chosen}</span></>}>
      {(close) => <Choices options={options} pick={(optionId, value) => { pick(optionId, value); close(); }} />}
    </Menu>
  );
}

/** All choices of an agent, with a search when there are many. */
export function Choices({ options, pick }: { options: AgentOption[]; pick: (optionId: string, value: string) => void }) {
  const [query, setQuery] = useState("");
  const wanted = query.trim().toLowerCase();
  const found = options.map((option) => ({
    option, choices: option.choices.filter(({ name, group }) => wanted === "" || `${group ?? ""} ${name}`.toLowerCase().includes(wanted)),
  })).filter(({ choices }) => choices.length > 0);
  const first = found[0];
  const keyDown = (event: KeyboardEvent) => {
    if (event.key !== "Enter" || event.nativeEvent.isComposing) return;
    event.preventDefault();
    if (wanted !== "" && first) pick(first.option.id, first.choices[0]!.value);
  };
  return (
    <>
      {options.some(({ choices }) => choices.length > MANY) && (
        <input className="menu-search" type="text" placeholder="Search" aria-label="Search" data-testid="model-search" spellCheck={false} onInput={(event) => setQuery(event.currentTarget.value)} onKeyDown={keyDown} />
      )}
      <div role="menu" aria-label="Model" className="menu-items">
        {found.map(({ option, choices }) => (
          <div key={option.id} role="group" aria-label={words(option.name)}>
            <p className="menu-title" aria-hidden>{words(option.name)}</p>
            {choices.map((choice, i) => (
              <div key={choice.value} role="none">
                {choice.group !== null && choice.group !== choices[i - 1]?.group && <p className="menu-group">{words(choice.group)}</p>}
                <button
                  type="button" role="menuitemradio" aria-checked={choice.value === option.value} data-testid="model-choice" data-option={option.id} data-value={choice.value}
                  onClick={() => pick(option.id, choice.value)}
                >
                  <span>{words(choice.name)}{choice.description && <small>{words(choice.description)}</small>}</span>
                  {choice.value === option.value && <Icon name="check" />}
                </button>
              </div>
            ))}
          </div>
        ))}
        {found.length === 0 && <p className="menu-group">Nothing found</p>}
      </div>
    </>
  );
}
