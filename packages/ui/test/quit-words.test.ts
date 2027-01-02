import { expect, it } from "vitest";
import { quitWords } from "../../../apps/desktop/src/quit-words.ts";

it("should say how many agents stop, and which ones go on", () => {
  const words = (working: number, goOn: number) => Object.values(quitWords({ working, goOn })).join(". ");
  expect(words(1, 1)).toBe("An agent is still working. It stops when you quit ADE, and goes on when you open it again.");
  expect(words(1, 0)).toBe("An agent is still working. It stops when you quit ADE. Send it a message the next time.");
  expect(words(3, 3)).toBe("3 agents are still working. They stop when you quit ADE, and go on when you open it again.");
  expect(words(3, 0)).toBe("3 agents are still working. They stop when you quit ADE. Send each of them a message the next time.");
  expect(words(3, 2)).toBe("3 agents are still working. They stop when you quit ADE. 2 of them go on when you open it again. The other one waits for a message.");
  expect(words(4, 1)).toBe("4 agents are still working. They stop when you quit ADE. 1 of them goes on when you open it again. The others wait for a message.");
});
