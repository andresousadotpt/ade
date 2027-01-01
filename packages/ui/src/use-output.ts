import type { CommandRow } from "@ade/client";
import { useEffect, useState } from "react";
import { client } from "./core.ts";
import { showHidden } from "./hidden-characters.ts";
import { outputs } from "./kept.ts";
import { readable, shorten } from "./tool-output.ts";

/** The output of a command, when it is unfolded. It stays so while the chat scrolls. */
export function useOutput(sessionId: string, row: CommandRow) {
  const key = `${sessionId}:${row.id}`;
  const [open, setOpen] = useState(() => outputs.has(key));
  const [output, setOutput] = useState(() => outputs.get(key));
  // Before its end, a command has no output.
  const ran = row.state !== "running" && row.ms !== null && row.write === undefined;
  useEffect(() => {
    if (!open || !ran || output !== undefined) return;
    let here = true;
    client.output(sessionId, row.id).then((text) => {
      const shown = shorten(readable(text));
      if (outputs.has(key)) outputs.set(key, shown);
      if (here) setOutput(shown);
    }, () => here && setOutput("[The output could not be loaded]"));
    return () => void (here = false);
  }, [open, ran, output, sessionId, row.id, key]);
  const toggle = () => {
    if (open) {
      outputs.delete(key);
      setOutput(undefined);
    } else outputs.set(key, undefined);
    setOpen(!open);
  };
  const command = showHidden(row.command).text;
  if (row.write !== undefined) return { open, toggle, text: command === "" ? "[No text]" : command };
  const rest = ran ? (output === undefined ? "Loading the output" : output === "" ? "[No output]" : output) : row.state === "running" ? "[The output is here when the command has ended]" : "";
  // The task is in the chat of the helper.
  if (row.helper && row.state !== "waiting") return { open, toggle, text: rest };
  return { open, toggle, text: `$ ${command}${rest && `\n${rest}`}` };
}
