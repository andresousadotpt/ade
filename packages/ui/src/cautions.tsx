import type { Cautions } from "@ade/client";
import { showHidden } from "./hidden-characters.ts";
import { Icon } from "./icons.tsx";
import { list } from "./variables.ts";

const shown = (names: string[]) => <span className="code-order">{showHidden(list(names)).text}</span>;

/** What a card says about the values of its command: if they are removed from the output, and who added them. */
export function AboutValues({ names, cautions: { short, unseen } = { short: [], unseen: [] } }: { names: string[]; cautions: Cautions | undefined }) {
  const removed = names.filter((name) => !short.includes(name));
  return (
    <>
      {removed.length > 0 && <li><Icon name="lock" /><span>{removed.length > 1 ? "The values" : "The value"}{short.length > 0 && <> of {shown(removed)}</>} {removed.length > 1 ? "are" : "is"} removed from the output</span></li>}
      {short.length > 0 && <li className="warn"><Icon name="alert" /><span>{shown(short)} {short.length > 1 ? "are" : "is"} too short to be removed from the output, or {short.length > 1 ? "have" : "has"} a short line</span></li>}
      {unseen.length > 0 && <li className="warn"><Icon name="alert" /><span>{shown(unseen)} {unseen.length > 1 ? "were" : "was"} added in a terminal, and an agent can do that, too. You can look at {unseen.length > 1 ? "them" : "it"} in Settings, Environment</span></li>}
    </>
  );
}
