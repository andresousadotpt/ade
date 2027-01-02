import { Icon } from "./icons.tsx";
import { Menu } from "./menu.tsx";
import { shown } from "./page.tsx";

/** One of a few, in the form of a schedule. */
export function Choice<T extends string | number | null>({ testId, label, text, options, value, pick, disabled }: { testId: string; label: string; text: string; options: readonly { value: T; name: string; about?: string }[]; value: T | undefined; pick: (value: T) => void; disabled: boolean }) {
  return (
    <Menu testId={testId} className="value-field choice-field schedule-choice" disabled={disabled} button={<><span className="cut">{text}</span><Icon name="down" size={14} /></>}>
      {(close) => (
        <div role="menu" aria-label={label} className="menu-items">
          {options.map((option) => (
            <button key={String(option.value)} type="button" role="menuitemradio" aria-checked={option.value === value} data-testid={`${testId}-choice`} data-name={option.name} onClick={() => { close(); pick(option.value); }}>
              <span>{shown(option.name)}{option.about && <small>{option.about}</small>}</span>
              {option.value === value && <Icon name="check" />}
            </button>
          ))}
        </div>
      )}
    </Menu>
  );
}
