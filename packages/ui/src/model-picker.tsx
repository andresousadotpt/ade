import type { Agent, AgentOption } from "@ade/client";
import { useEffect, useState, useSyncExternalStore, type KeyboardEvent, type ReactNode } from "react";
import { AgentIcon } from "./agent-icon.tsx";
import { client, entry } from "./core.ts";
import { favourites, fits, isFavourite, shownModels, toggleFavourite, type Model } from "./favourite-models.ts";
import { showHidden } from "./hidden-characters.ts";
import { Icon } from "./icons.tsx";
import { Menu } from "./menu.tsx";

const words = (text: string) => showHidden(text).text;
const current = (option: AgentOption) => words(option.choices.find(({ value }) => value === option.value)?.name ?? option.value);
const isModel = ({ category }: AgentOption) => category === "model";
const STARS = "";
const isMac = navigator.userAgent.includes("Mac");

type Props = {
  testId: string;
  disabled?: boolean;
  /** The chosen agent. Undefined: none is chosen, or its server didn't say its name yet. */
  agent: Pick<Agent, "id" | "name" | "icon"> | undefined;
  /** What stands on the button when the agent offers no choices. */
  name: string;
  options: AgentOption[];
  /** In a form. A session keeps its agent. */
  agents?: Agent[];
  /** The key of the server with the agents. */
  server: string;
  end?: boolean;
  /** Another agent, maybe with one of its models. */
  pickAgent?: (agent: string, options: Record<string, string>) => void;
  pick: (optionId: string, value: string) => void;
  /** Before the Marketplace opens. */
  leave?: () => void;
  /** It adds one more model and keeps the chosen ones. This is the agent that it shows first. */
  adds?: string;
  signIn?: { disabled: boolean; open: (agent: string) => void };
};

/** The agent, its model, and how hard it thinks. All names are the agent's own. */
export function ModelPicker(props: Props) {
  const { testId, disabled, agent, name, options, agents, end, adds } = props;
  if (adds !== undefined) return <Menu testId={testId} panel end={end} className="icon-button" disabled={disabled} label={name} button={<Icon name="plus" />}>{(close) => <Picker {...props} close={close} />}</Menu>;
  const [model, ...others] = [...options].sort((a, b) => Number(isModel(b)) - Number(isModel(a)));
  // "Default" says nothing beside the name of a model.
  const chosen = model ? [current(model), ...others.map(current).filter((other) => other.toLowerCase() !== "default")] : [words(name)];
  return (
    <Menu
      testId={testId} panel end={end} className="pill model-button" disabled={disabled || (options.length === 0 && !agents?.length)}
      label={[...(agent && model ? [words(agent.name)] : []), ...chosen].join(", ")}
      button={<>{agent && <AgentIcon name={agent.name} icon={agent.icon} />}<span className="cut"><b>{chosen[0]}</b>{chosen.slice(1).map((other) => ` ${other}`)}</span></>}
    >
      {(close) => <Picker {...props} close={close} />}
    </Menu>
  );
}

/** What each agent offered the last time. */
function useOffers(server: string, agents: Agent[] | undefined): Map<string, AgentOption[]> | undefined {
  const [offers, setOffers] = useState<Map<string, AgentOption[]>>();
  useEffect(() => {
    if (!agents) return;
    let on = true;
    const ask = async ({ id }: Agent) => [id, await client.server(server)?.options.ofAgent(id).catch(() => []) ?? []] as const;
    void Promise.all(agents.map(ask)).then((all) => on && setOffers(new Map(all)));
    return () => void (on = false);
  }, [server, agents]);
  return offers;
}

function Picker({ agent, options, agents, server, pickAgent, pick, signIn, leave, adds, close }: Props & { close: () => void }) {
  useSyncExternalStore(favourites.subscribe, favourites.get);
  const offers = useOffers(server, agents);
  const [tab, setTab] = useState(agent?.id ?? adds);
  const [query, setQuery] = useState("");
  const [all, setAll] = useState(false);
  const rail: Pick<Agent, "id" | "name" | "icon">[] = agents ?? (agent ? [agent] : []);
  const of = (id: string) => (id === agent?.id && options.length > 0 ? options : offers?.get(id) ?? []);
  const modelsOf = (id: string): Model[] => of(id).filter(isModel).flatMap((option) => option.choices.map((choice) => ({ agent: id, option, choice })));
  const starred = ({ agent, option, choice }: Model) => ({ agent, option: option.id, value: choice.value });
  const isChosen = (model: Model) => model.agent === agent?.id && model.choice.value === model.option.value;

  const here = tab === STARS ? rail.flatMap(({ id }) => modelsOf(id)).filter((model) => isFavourite(starred(model))) : tab === undefined ? [] : modelsOf(tab);
  const wanted = query.trim().toLowerCase();
  const found = here.filter((model) => wanted === "" || fits(model, wanted));
  const models = shownModels(found, isChosen, all || wanted !== "");
  // Another model can have other efforts, so those of the chosen one stand here only.
  const others = tab === agent?.id ? options.filter((option) => !isModel(option)) : [];
  const model = options.find(isModel);

  const use = ({ agent: id, option, choice }: Model) => {
    if (id === agent?.id) pick(option.id, choice.value);
    else pickAgent?.(id, { [option.id]: choice.value });
    close();
  };
  const open = (id: string) => {
    setQuery("");
    setAll(false);
    setTab(id);
    if (id === STARS || id === agent?.id || (adds !== undefined && (!offers || of(id).length > 0))) return;
    pickAgent?.(id, {});
    // Nobody knows its models before it ran once, so nothing is left to choose.
    if (offers && of(id).length === 0) close();
  };
  const keyDown = (event: KeyboardEvent) => {
    if (event.nativeEvent.isComposing) return;
    const digit = (isMac ? event.metaKey : event.ctrlKey) && !event.altKey && !event.shiftKey ? /^Digit([1-9])$/.exec(event.code)?.[1] : undefined;
    const model = digit ? models[Number(digit) - 1] : event.key === "Enter" && wanted !== "" && event.target instanceof HTMLInputElement ? models[0] : undefined;
    if (!model) return;
    event.preventDefault();
    event.stopPropagation();
    use(model);
  };
  // The form keeps what was typed.
  const add = () => {
    close();
    leave?.();
    entry.addAgent?.();
  };
  return (
    <div className="picker" role="dialog" aria-label="Agent and model" data-testid="model-picker" onKeyDown={keyDown}>
      <div className="picker-rail" role="tablist" aria-orientation="vertical" aria-label="Agents">
        <Tab name="Favourites" testId="favourites-tab" on={tab === STARS} open={() => open(STARS)}><Icon name="star" size={18} /></Tab>
        <hr />
        {rail.map(({ id, name, icon }) => <Tab key={id} name={words(name)} testId="agent-choice" value={id} on={tab === id} open={() => open(id)}><AgentIcon name={name} icon={icon} size={20} /></Tab>)}
        <button type="button" className="picker-add" data-testid="picker-add-agent" aria-label="Add an agent" title="Add an agent" onClick={add}><Icon name="plus" size={18} /></button>
      </div>
      <div className="picker-models">
        <label className="picker-search"><Icon name="search" /><input type="text" placeholder="Search models" aria-label="Search models" data-testid="model-search" spellCheck={false} onInput={(event) => setQuery(event.currentTarget.value)} value={query} /></label>
        <div className="picker-list" role="menu" aria-label="Model">
          {models.map((model, i) => (
            <Row
              key={`${model.agent} ${model.choice.value}`} model={model} agent={rail.find(({ id }) => id === model.agent)} group={tab === STARS || model.choice.group === models[i - 1]?.choice.group ? null : model.choice.group}
              number={i < 9 ? i + 1 : undefined} on={isChosen(model)} star={isFavourite(starred(model))} use={() => use(model)} turn={() => toggleFavourite(starred(model))}
            />
          ))}
          {models.length < found.length && <button type="button" role="menuitem" className="picker-more" data-testid="models-more" onClick={() => setAll(true)}>Show {found.length - models.length} more</button>}
          {models.length === 0 && <p className="picker-empty">{wanted !== "" ? "Nothing found" : tab === STARS ? "Models with a star stand here." : tab === undefined ? "Choose an agent on the left." : agents && !offers ? "Loading" : `${words(rail.find(({ id }) => id === tab)?.name ?? "The agent")} says which models it has when it runs for the first time.`}</p>}
        </div>
      </div>
      {others.length > 0 && (
        <div className="picker-options">
          {others.map((option) => (
            <div key={option.id} role="menu" aria-label={words(option.name)}>
              <p className="picker-title"><span>{words(option.name)}</span><small className="cut">{model && current(model)}</small></p>
              {option.choices.map(({ value, name, description }) => (
                <button key={value} type="button" role="menuitemradio" aria-checked={value === option.value} title={words(description) || undefined} data-testid="model-choice" data-option={option.id} data-value={value} onClick={() => { pick(option.id, value); close(); }}>
                  <span>{words(name)}</span>{value === option.value && <Icon name="check" />}
                </button>
              ))}
            </div>
          ))}
        </div>
      )}
      {signIn && agent && tab === agent.id && (
        <footer><button type="button" className="secondary" data-testid="new-session-sign-in" disabled={signIn.disabled} onClick={() => { close(); signIn.open(agent.id); }}>Sign in to {words(agent.name)}</button></footer>
      )}
    </div>
  );
}

const Tab = ({ name, testId, value, on, open, children }: { name: string; testId: string; value?: string; on: boolean; open: () => void; children: ReactNode }) => (
  <button type="button" role="tab" aria-selected={on} aria-label={name} title={name} data-testid={testId} data-value={value} onClick={open}>{children}</button>
);

function Row({ model: { option, choice }, agent, group, number, on, star, use, turn }: {
  model: Model; agent: Pick<Agent, "name" | "icon"> | undefined; group: string | null; number: number | undefined; on: boolean; star: boolean; use: () => void; turn: () => void;
}) {
  const name = words(choice.name);
  return (
    <div role="none">
      {group !== null && <p className="menu-group">{words(group)}</p>}
      <div role="none" className="picker-row">
        <button type="button" role="menuitemradio" aria-checked={on} aria-label={name} data-testid="model-choice" data-option={option.id} data-value={choice.value} onClick={use}>
          {agent && <AgentIcon name={agent.name} icon={agent.icon} size={18} />}
          <span className="picker-name">{name}</span>
          {on && <Icon name="check" />}
          <small className="cut" title={words(choice.description)}>{words(choice.description)}</small>
        </button>
        <button type="button" className="picker-star" aria-pressed={star} aria-label={`${name} is a favourite`} title={star ? "Take it out of the favourites" : "Add it to the favourites"} data-testid="model-star" data-value={choice.value} onClick={turn}><Icon name="star" /></button>
        {number && <kbd aria-hidden>{isMac ? `⌘${number}` : `Ctrl ${number}`}</kbd>}
      </div>
    </div>
  );
}
