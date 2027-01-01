import type { AdeClient, FolderInfo } from "@ade/client";
import { useCallback, useEffect, useRef, useState } from "react";
import { client } from "./core.ts";

/** Wait for a pause in typing. */
const PAUSE = 250;
export type Checked = { server: string; folder: string; info?: FolderInfo; problem?: string };

/**
 * What Git knows about the folder in the form. `check` gives the answer for a folder now, because a
 * session must not start before it is known if it gets a separate copy.
 */
export function useFolderInfo(server: string, folder: string, connected: boolean): { checked: Checked | undefined; check: (folder: string) => Promise<Checked> } {
  const [checked, setChecked] = useState<Checked>();
  const asked = useRef<{ from: AdeClient; folder: string; answer: Promise<Checked> }>(undefined);
  const check = useCallback((wanted: string) => {
    const from = client.at(server);
    if (asked.current?.folder === wanted && asked.current.from === from) return asked.current.answer;
    const answer = from.folder(wanted).then(
      (info): Checked => ({ server, folder: wanted, info }),
      (error: unknown): Checked => {
        // Not kept, so that the next try asks again.
        if (asked.current?.answer === answer) asked.current = undefined;
        return { server, folder: wanted, problem: error instanceof TypeError ? "The server did not answer" : (error as Error).message };
      },
    );
    asked.current = { from, folder: wanted, answer };
    void answer.then((result) => setChecked((old) => (asked.current === undefined || asked.current.answer === answer ? result : old)));
    return answer;
  }, [server]);
  useEffect(() => {
    if (!connected || folder === "") return;
    const timer = setTimeout(() => void check(folder), PAUSE);
    return () => clearTimeout(timer);
  }, [folder, connected, check]);
  return { checked: checked?.folder === folder && checked.server === server ? checked : undefined, check };
}
