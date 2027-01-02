import type { CommandRow, OnServer, SentCode } from "@ade/client";
import { judge } from "./checks.ts";
import { showHidden } from "./hidden-characters.ts";
import type { IconName } from "./icons.tsx";
import { commandWords, list } from "./variables.ts";

// What the chat says about a command on another server. What could not be checked never looks like a failed test.

export type Step = { icon: IconName; tone: "" | "good" | "running" | "warn" | "failed"; words: string; /** The command or the file. */ code?: string; side?: string };
const count = (files: number) => (files === 0 ? "" : files === 1 ? "1 file not committed yet" : `${files} files not committed yet`);

export function taskWords(row: CommandRow, server: OnServer): { title: string; steps: Step[] } {
  const name = showHidden(server.name).text;
  const isFile = row.write !== undefined;
  const what = row.write ?? row.command;
  const runs = row.state === "running";
  const code: Step = row.code ? { icon: "check", tone: "good", words: `${name} has the code of this session`, side: count(row.code.uncommitted) }
    : runs ? { icon: "running", tone: "running", words: server.stage === "sends" ? `Sending the code to ${name}` : `${name} makes its copy ready` } : { icon: "minus", tone: "", words: "The code did not get there" };
  const steps = [code];
  const add = (step: Step) => steps.push(step);
  if (row.problem !== undefined) {
    add({ icon: "alert", tone: "warn", words: showHidden(row.problem).text });
    add({ icon: isFile ? "file" : "terminal", tone: "", words: "", code: what });
    return { title: /could not check/i.test(row.problem) ? `Could not check on ${name}` : row.ms !== null && !isFile ? `Ended early on ${name}` : `${isFile ? "Could not write" : "Could not run"} this on ${name}`, steps };
  }
  if (runs) {
    if (server.stage === "waits") {
      add({ icon: "alert", tone: "warn", words: isFile ? "Wants to write" : "Wants to run", code: what });
      return { title: `Waits for your yes on ${name}`, steps };
    }
    if (server.stage === "runs") add({ icon: "running", tone: "running", words: isFile ? "Writing" : "Running", code: what });
    else if (row.code) add({ icon: "running", tone: "running", words: `${name} makes its copy ready` });
    return { title: `${row.check ? "Checking" : "Working"} on ${name}`, steps };
  }
  if (row.state === "refused") {
    add({ icon: "close", tone: "", words: isFile ? "You didn't allow writing" : "You didn't allow", code: what });
    return { title: `Not allowed on ${name}`, steps };
  }
  if (row.state === "cancelled") {
    add({ icon: "minus", tone: "", words: "Stopped", code: what });
    return { title: `Stopped on ${name}`, steps };
  }
  if (isFile) {
    add({ icon: "check", tone: "good", words: "Wrote", code: what });
    return { title: `Wrote a file on ${name}`, steps };
  }
  const { end, failed } = commandWords(row);
  const check = judge(row);
  if (check) {
    add({ icon: check.failed ? "alert" : "check", tone: check.failed ? "failed" : "good", words: check.title, code: what, side: end });
    return { title: check.failed ? `Checked on ${name}: 1 problem` : `Checked on ${name}`, steps };
  }
  add({ icon: failed ? "alert" : "check", tone: failed ? "failed" : "good", words: "Ran", code: what, side: end });
  return { title: failed ? `Ran on ${name}, with an error` : `Ran on ${name}`, steps };
}

export function leftWords({ leftOut, more }: SentCode): string {
  const names = leftOut.map((path) => showHidden(path).text);
  return `Stayed here: ${more > 0 ? `${names.join(", ")} and ${more} more` : list(names)}`;
}
