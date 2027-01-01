import { serverOf, type CodeRef } from "@ade/client";
import { useEffect, useState } from "react";
import { client } from "./core.ts";
import { isProject, lastPart, placeOf } from "./issue-lists.ts";

// Which folder of a server is a project at GitHub or GitLab.

const FOLDERS = "ade:issue-folders";
/** So many folders are looked at. */
const TRIED = 8;
type Of = Pick<CodeRef, "address" | "project">;
const keyOf = (server: string, { address, project }: Of): string => `${server} ${placeOf(address, project)}`;

function saved(): Record<string, string> {
  try {
    const all: unknown = JSON.parse(localStorage.getItem(FOLDERS) ?? "{}");
    return typeof all === "object" && all !== null && !Array.isArray(all) ? (all as Record<string, string>) : {};
  } catch {
    return {};
  }
}
/** The user works there, so the next session begins there. */
export const rememberFolder = (server: string, project: Of, folder: string): void => localStorage.setItem(FOLDERS, JSON.stringify({ ...saved(), [keyOf(server, project)]: folder }));

/** The folders of sessions there. One with the name of the project is first, and a copy that ADE made is none. */
export function foldersToTry(sessions: readonly { id: string; folder: string | null; worktree: boolean; project: string; updatedAt: number }[], server: string, project: string): string[] {
  const name = lastPart(project).toLowerCase();
  const fits = (one: { project: string }) => Number(one.project.toLowerCase() === name);
  const here = sessions.filter(({ id, folder, worktree }) => serverOf(id) === server && folder !== null && !worktree);
  here.sort((a, b) => fits(b) - fits(a) || b.updatedAt - a.updatedAt);
  return [...new Set(here.map(({ folder }) => folder!))].slice(0, TRIED);
}

/** What the user chose the last time, or a folder whose branches go to this project. "": there is none. Undefined: ADE looks. */
export function useFolderFor(server: string, { address, project }: Of, on: boolean): string | undefined {
  const key = keyOf(server, { address, project });
  const [found, setFound] = useState<{ key: string; folder: string }>();
  useEffect(() => {
    if (!on || found?.key === key) return;
    let here = true;
    const last = saved()[key];
    const look = async () => {
      if (typeof last === "string") return last;
      for (const folder of foldersToTry(client.sessions(), server, project)) {
        const info = await client.at(server).folder(folder).catch(() => undefined);
        if (!here) return "";
        if (isProject(info?.origin, { address, project })) return folder;
      }
      return "";
    };
    void look().then((folder) => { if (here) setFound({ key, folder }); });
    return () => void (here = false);
  }, [key, on]);
  return found?.key === key ? found.folder : undefined;
}
