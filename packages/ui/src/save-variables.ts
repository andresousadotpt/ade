import type { Environment, SealedBox, Server, Shared, Variable } from "@ade/client";
import type { Answers, Choice, Holder, Spread } from "./all-variables.ts";
import { client } from "./core.ts";
import { seal } from "./seal.ts";
import { serverName } from "./server-words.ts";

/** What the dialogs know about all servers. */
export type Book = { servers: Server[]; answers: Answers; shared: Shared | undefined; all: Spread[]; choices: Choice[] };

/** With this computer as the only server there is nobody to seal for, and the value never leaves it. */
export const isAlone = ({ servers }: Book): boolean => servers.every(({ key }) => key === "");

export const recipientOf = ({ shared }: Book, server: Server): string | null | undefined => shared?.machines.find(({ id }) => id === server.id)?.recipient;

export type Entry = { id: string; name: string; kind: Variable["kind"]; environment: Environment | null };
/** A value for one server, and the key that the project has there. */
export type Place = { server: Server; project: string | null; value: string };

/** Seals each value for its server, here in the page, and then tells the group. All or none. */
export async function send(book: Book, entries: { entry: Entry; places: Place[] }[]): Promise<void> {
  const boxes: SealedBox[] = [];
  for (const { entry, places } of entries) {
    for (const { server, project, value } of places) {
      const recipient = recipientOf(book, server);
      if (!recipient || server.id === undefined) throw new Error(`${server.name} has no key for variables yet. Update ADE there first`);
      boxes.push({ id: entry.id, machine: server.id, sealed: await seal(recipient, { ...entry, project }, value) });
    }
  }
  await client.home.giveBoxes(boxes);
}

/** One request can have as many. */
const AT_ONCE = 1_000;
/** Takes variables away from servers. They still know the values. */
export async function takeAway(boxes: { id: string; machine: string }[]): Promise<void> {
  for (let i = 0; i < boxes.length; i += AT_ONCE) await client.home.giveBoxes(boxes.slice(i, i + AT_ONCE).map((box) => ({ ...box, sealed: null })));
}
export const boxesOn = (id: string, servers: Server[]): { id: string; machine: string }[] => servers.flatMap((server) => (server.id === undefined ? [] : [{ id, machine: server.id }]));

/** Lets a server that has it seal the value for others. This computer signs what comes back, so it takes only what it asked for. */
export async function passOn(book: Book, { server: from, variable, since }: Holder, to: { server: Server; project: string | null }[]): Promise<void> {
  const { id, name, kind, environment } = variable;
  const servers = to.flatMap(({ server, project }) => (server.id === undefined ? [] : [{ machine: server.id, project }]));
  const sealed = await client.at(from.key).sealVariable(id, servers);
  const boxes = servers.flatMap(({ machine }) => sealed.filter((box) => box.machine === machine && box.id === id && typeof box.sealed === "string"));
  if (boxes.length !== servers.length || sealed.length !== servers.length) throw new Error(`${serverName(from)} gave something else than what ADE asked for. Nothing is changed`);
  // Nobody here can look into the boxes. So each server gets the label that is right, and compares it.
  const labels = await Promise.all(to.map(({ server, project }) => seal(recipientOf(book, server)!, { id, name, kind, environment, project }, "")));
  await client.home.giveBoxes(boxes.map(({ machine, sealed }, i) => ({ id, machine, sealed, since, label: labels[i]! })));
}
