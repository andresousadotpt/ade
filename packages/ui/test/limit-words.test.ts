import type { Session } from "@ade/client";
import { expect, test } from "vitest";
import { limitWords, untilWords } from "../src/limit-words.ts";
import { groupSessions, statusOf } from "../src/session-list.ts";

const at = (day: number, hour: number, minute = 0) => new Date(2027, 0, day, hour, minute).getTime();
const now = at(4, 12);

test("says a time as short as it can be understood", () => {
  expect(untilWords(at(4, 14, 30), now)).toBe("14:30");
  expect(untilWords(at(5, 9), now)).toBe("Tue 09:00");
  expect(untilWords(at(11, 9), now)).toBe("11 Jan, 09:00");
  expect(untilWords(at(3, 9), now)).toBe("3 Jan, 09:00");
  expect(untilWords(new Date(9999, 11, 30, 22).getTime(), now)).toBe("30 Dec 9999, 22:00");
});

test("says what happens with the limit, and offers only a time that is still to come", () => {
  const until = at(4, 14, 30);
  expect(limitWords({ until: null, waits: false }, now)).toEqual({ text: "The agent didn't say when the limit ends" });
  expect(limitWords({ until, waits: false }, now)).toEqual({ text: "The limit ends at 14:30", at: "14:30" });
  expect(limitWords({ until, waits: true }, now)).toEqual({ text: "Continues at 14:30" });
  expect(limitWords({ until, waits: false }, until)).toEqual({ text: "The limit ended at 14:30" });
  expect(limitWords({ until, waits: true }, until)).toEqual({ text: "The limit is over. It continues soon" });
});

test("the list says until when a session waits", () => {
  const session = (limit: Session["limit"]) => ({ id: "a", title: "", project: "", agent: "", branch: null, status: "done", statusAt: 0, settled: false, limit }) as Session;
  const waits = session({ until: at(4, 14, 30), waits: true });
  const rests = session({ until: at(4, 14, 30), waits: false });
  expect(statusOf(waits, now)).toEqual({ words: "Until 14:30", icon: "clock" });
  expect(statusOf(rests, now)).toEqual({ words: "Limit reached", icon: "clock" });
  expect(groupSessions([waits]).working).toHaveLength(1);
  expect(groupSessions([rests]).done).toHaveLength(1);
});
