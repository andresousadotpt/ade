import type { Session } from "@ade/client";
import { expect, it } from "vitest";
import { groupSessions } from "../src/session-list.ts";

// From the review of the list on a phone. docs/phone.md: "Search looks for titles, projects and branches".

const session = { id: "s1", title: "Fix the login", project: "acme-api", branch: "ade/rate-limits", agent: "one", status: "done", settled: false, statusAt: 0, schedule: null } as unknown as Session;

it("finds a session by its branch", () => {
  expect(groupSessions([session], "rate-limits").done.map(({ id }) => id)).toEqual(["s1"]);
});
