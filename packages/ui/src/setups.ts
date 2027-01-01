import type { FoundSetup, SavedSetup, Server, Session, Setup, SetupChoices } from "@ade/client";
import { useEffect, useState } from "react";
import { uploadAgain } from "./attachments.ts";
import { client } from "./core.ts";
import { changeServer, newSession } from "./drafts.ts";
import { showHidden } from "./hidden-characters.ts";
import { NOTHING, type Chosen, type Gap } from "./setup-choices.ts";
import { serverName } from "./server-words.ts";

// Saved ways to start a session. docs/setups.md is the contract. A setup only fills the form: the user looks at it, and
// presses Start.

type Fields = typeof newSession;
type Change = (part: Partial<Fields>) => void;
const shown = (text: string) => showHidden(text).text;
const wordsOf = (error: unknown) => (error instanceof TypeError ? "The server did not answer" : (error as Error).message);

/** All setups of the group. Undefined while nobody knows, and with a server that has none of this. */
export function useSetups(): { setups: SavedSetup[] | undefined; load: () => Promise<SavedSetup[] | undefined> } {
  const [setups, setSetups] = useState<SavedSetup[]>();
  const load = () => client.home.setups().then((found) => {
    setSetups(found);
    return found;
  }, (error: unknown) => void console.warn("setups", error));
  useEffect(() => {
    void load();
    return client.home.onShared(() => void load());
  }, []);
  return { setups, load };
}

const GAPS: { [part in keyof Fields]?: Gap["what"][] } = { agent: ["agent", "model"], options: ["model"], folder: ["project"], apps: ["app"], variables: ["variable"] };
/** What is still missing after the user chose something else. */
export const gapsAfter = (missing: Gap[], part: Partial<Fields>): Gap[] => {
  const gone = Object.keys(part).flatMap((name) => GAPS[name as keyof Fields] ?? []);
  return gone.length === 0 || "missing" in part ? missing : missing.filter(({ what }) => !gone.includes(what));
};

/** The text of the setup, and what the user has typed, when it isn't from the last setup. */
export function textWith(next: string, last: string | undefined, typed: string): string {
  const own = typed.trim();
  if (own === "" || own === last?.trim()) return next;
  return next.trim() === "" || own === next.trim() ? typed : `${next}\n\n${own}`;
}

const keyOf = (setup: SavedSetup, server: string) => `${setup.id} ${setup.at} ${server}`;

/** Fills the form. The server then says what the rest is there: see useSetup(). Another server can have written the text, so nothing in it stays hidden. */
export function pickSetup(picked: SavedSetup | null, servers: Server[]): void {
  const setup = picked && { ...picked, text: shown(picked.text.replace(/\r\n?/g, "\n")) };
  const text = textWith(setup?.text ?? "", newSession.setup?.text, newSession.text);
  if (!setup) return void Object.assign(newSession, { ...NOTHING, text });
  const own = setup.server && servers.find(({ id }) => id === setup.server!.machine);
  if (own && own.key !== newSession.server) {
    changeServer(own.key);
    uploadAgain();
  }
  const { options, worktree, permission, variables } = setup;
  Object.assign(newSession, { ...NOTHING, setup, text, options: { ...options }, worktree, permission, variables, agent: "", folder: "" });
  if (setup.server && !own) {
    newSession.missing = [{ what: "server", words: `The server ${shown(setup.server.name)} is not in your group any more. Choose another one` }];
    newSession.looked = keyOf(setup, newSession.server);
  }
}

/** Asks the server about the chosen setup, once for each of the two. */
export function useSetup(fields: Fields, server: string, connected: boolean, change: Change): { looking: boolean } {
  const { setup } = fields;
  const key = setup ? keyOf(setup, server) : "";
  const looking = setup !== null && fields.looked !== key;
  const wanted = looking && connected && fields.looked !== `${key} no`;
  useEffect(() => {
    if (!setup || !wanted) return;
    let on = true;
    client.at(server).checkSetup(setup).then(
      (found) => on && change(partOf(found, key)),
      (error: unknown) => on && change({ missing: [{ what: "server", words: wordsOf(error) }], looked: `${key} no` }),
    );
    return () => void (on = false);
  }, [key, wanted]);
  return { looking: looking && fields.looked !== `${key} no` };
}

/** What a button under the form does about a server that is gone, or didn't answer: the one in the form is asked again. */
export const lookAgain: Partial<Fields> = { missing: [], looked: "" };
/** The setup was just made from what is in the form, so nobody has to look at it again. */
export const justSaved = (setup: SavedSetup, server: string): Partial<Fields> => ({ setup, variables: setup.variables, missing: [], looked: keyOf(setup, server) });

/** What a session in this folder may use. Undefined while nobody knows, and on a server that has none of this. */
export function useChoices(server: string, folder: string | undefined): SetupChoices | undefined {
  const [known, setKnown] = useState<{ at: string; choices: SetupChoices }>();
  const at = `${server} ${folder}`;
  useEffect(() => {
    if (folder === undefined) return;
    let on = true;
    client.at(server).setupChoices(folder).then((choices) => on && setKnown({ at, choices }), (error: unknown) => console.warn("choices", error));
    return () => void (on = false);
  }, [at]);
  return known?.at === at ? known.choices : undefined;
}

/** What one click on an app does. Null is all of them. */
export function appsWith(all: readonly string[], chosen: string[] | null, id: string): string[] | null {
  const now = chosen ?? all;
  const next = now.includes(id) ? now.filter((one) => one !== id) : [...now, id];
  return all.every((one) => next.includes(one)) ? null : next;
}
/** "3 apps", "1 of 3 apps" or "No apps". */
export function appsText(all: readonly string[], chosen: string[] | null): string {
  const count = `${all.length} ${all.length === 1 ? "app" : "apps"}`;
  if (chosen === null) return count;
  const few = all.filter((id) => chosen.includes(id)).length;
  return few === 0 ? "No apps" : few === all.length ? count : `${few} of ${count}`;
}

/** What stands below the name of a setup in the list. */
export function aboutSetup({ agent, server, project }: SavedSetup, servers: readonly Server[]): string {
  const known = server && servers.find(({ id }) => id === server.machine);
  return [shown(agent.name), shown(project.name), server && `on ${known ? serverName(known) : shown(server.name)}`].filter(Boolean).join(", ");
}

// The form can open for a session that becomes a setup.
let opening: { save: boolean; problem?: string } = { save: false };
export function takeOpening(): typeof opening {
  const now = opening;
  opening = { save: false };
  return now;
}
/** Fills the form with the choices of a session. Its dialog opens together with it. */
export async function openFormOf(session: Session, server: Server): Promise<void> {
  try {
    await formOf(session, server.key);
    opening = { save: true };
  } catch (error) {
    opening = { save: false, problem: `${serverName(server)} can't say how this session began: ${wordsOf(error)}` };
  }
}

const partOf = ({ folder, agent, apps, appNames, missing }: FoundSetup, looked: string): Partial<Fields> => ({ folder: folder ?? "", agent: agent ?? "", apps, appNames, missing, looked });

/** The choices that an older server doesn't know. Nothing when there are none, so that it can start the rest. */
export function moreOf({ setup, permission, apps, variables }: Fields, canEdit: boolean): Pick<Chosen, "permission" | "apps" | "variables"> & { setup: string | null } | undefined {
  const more = { setup: setup?.name ?? null, permission: canEdit ? permission : "ask" as const, apps, variables };
  return setup || more.permission !== "ask" || apps !== null || variables.length > 0 ? more : undefined;
}

/** What the form is, under a name. */
export async function setupOf(fields: Fields, { agent, ...wanted }: Omit<Setup, "project" | "agent" | "options" | "apps"> & { agent: string }): Promise<Setup> {
  const { project, apps } = await client.at(fields.server).aboutSetup({ folder: fields.folder.trim(), apps: fields.apps });
  return { ...wanted, project, agent: { id: fields.agent, name: agent }, options: fields.options, apps };
}

/** Puts the choices of a session into the form, to save them. */
async function formOf(session: Session, server: string): Promise<void> {
  const about = await client.at(server).aboutSetup({ session: session.id });
  if (newSession.server !== server) {
    changeServer(server);
    uploadAgain();
  }
  Object.assign(newSession, {
    ...NOTHING, agent: session.agent, folder: about.project.path, text: about.text ?? "", options: about.options ?? {}, worktree: session.worktree,
    permission: session.permission ?? "ask", apps: about.apps?.map(({ id }) => id) ?? null,
  });
}
