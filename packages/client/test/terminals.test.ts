import { expect, test } from "vitest";
import type { ClientMessage } from "../src/index.ts";
import { Terminals } from "../src/terminals.ts";

const quiet = { data: () => {}, restarted: () => {}, exit: () => {} };

test("the command of a button is sent once, and not again after a lost connection", () => {
  const sent: ClientMessage[] = [];
  let online = false;
  const terminals = new Terminals((message) => online && sent.push(message) > 0);
  terminals.open(1, "shell", "s1", 80, 24, quiet, "dev");
  expect(sent).toEqual([]);
  // The first connection still brings it.
  online = true;
  terminals.connected();
  terminals.connected();
  expect(sent.map((message) => "command" in message ? message.command : undefined)).toEqual(["dev", undefined]);
});
