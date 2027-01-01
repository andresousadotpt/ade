import type { FolderInfo } from "@ade/client";
import { useCallback, useEffect, useRef, useState } from "react";
import { client } from "./core.ts";

/** Wait for a pause in typing. */
const PAUSE = 250;
export type Checked = { folder: string; info?: FolderInfo; problem?: string };

/**
 * What Git knows about the folder in the form. `check` gives the answer for a folder now, because a
 * session must not start before it is known if it gets a separate copy.
 */
export function useFolderInfo(folder: string, connected: boolean): { checked: Checked | undefined; check: (folder: string) => Promise<Checked> } {
  const [checked, setChecked] = useState<Checked>();
  const asked = useRef<{ folder: string; answer: Promise<Checked> }>(undefined);
  const check = useCallback((wanted: string) => {
    if (asked.current?.folder === wanted) return asked.current.answer;
    const answer = client.folder(wanted).then(
      (info): Checked => ({ folder: wanted, info }),
      (error: unknown): Checked => {
        // Not kept, so that the next try asks again.
        if (asked.current?.answer === answer) asked.current = undefined;
        return { folder: wanted, problem: error instanceof TypeError ? "The server did not answer" : (error as Error).message };
      },
    );
    asked.current = { folder: wanted, answer };
    void answer.then((result) => setChecked((old) => (asked.current === undefined || asked.current.answer === answer ? result : old)));
    return answer;
  }, []);
  useEffect(() => {
    if (!connected || folder === "") return;
    const timer = setTimeout(() => void check(folder), PAUSE);
    return () => clearTimeout(timer);
  }, [folder, connected, check]);
  return { checked: checked?.folder === folder ? checked : undefined, check };
}
