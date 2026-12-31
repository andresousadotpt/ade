import { afterEach, expect, it, vi } from "vitest";
import { TerminalWriter } from "../src/terminal-writer.ts";

afterEach(() => void vi.unstubAllGlobals());

it("lets the end of a program wait for its output", async () => {
  vi.stubGlobal("requestAnimationFrame", (run: () => void) => setTimeout(run, 1));
  vi.stubGlobal("cancelAnimationFrame", clearTimeout);
  vi.stubGlobal("document", { visibilityState: "visible" });
  const log: string[] = [];
  let confirmed = 0;
  const writer = new TerminalWriter((data, done) => {
    log.push(`${data.length} bytes`);
    setTimeout(done, 2);
  }, (bytes) => (confirmed += bytes));
  // More than one portion.
  writer.push(new Uint8Array(40 * 1024));
  writer.afterwards(() => log.push("ended"));
  await vi.waitFor(() => expect(log.at(-1)).toBe("ended"));
  expect(log.length).toBeGreaterThan(2);
  expect(confirmed).toBe(40 * 1024);
  writer.afterwards(() => log.push("at once"));
  expect(log.at(-1)).toBe("at once");
});
