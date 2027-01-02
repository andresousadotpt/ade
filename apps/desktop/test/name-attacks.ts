// Attacks from the review of names with `@`, in the real app, with a pretend server. Each check says what should be.
// Usage: node test/name-attacks.ts, on a screen
import { rmSync } from "node:fs";
import { isDeepStrictEqual } from "node:util";
import type { ElectronApplication } from "playwright-core";
import { FakeServer } from "../../../packages/client/test/fake-server.ts";
import { check, finish, folder, launch, until } from "./harness.ts";

const id = (name: string) => `[data-testid="${name}"]`;
const composer = id("composer");
const server = await new FakeServer().start();
server.agents = [{ id: "claude", name: "Claude" }];
for (const session of ["one", "two"]) server.add(session, { kind: "notice", rowId: "n0", level: "info", text: "Started" });
server.files = ["src/orders.ts", "old/orders.ts"];
let app: ElectronApplication | undefined;
try {
  const { app: started, page } = await launch({ ADE_URL: server.url, ADE_TOKEN: server.token });
  app = started;
  const open = async (session: string) => {
    await page.click(id(`session-${session}`));
    await until(`${session} is open`, async () => (await page.locator(composer).getAttribute("data-session")) === session);
    await page.click(composer);
  };
  const prompts = () => server.received.filter((m) => m.type === "prompt");
  const pick = async (path: string) => {
    await page.keyboard.type("@orders");
    const row = page.locator(`${id("suggestion")}[title="${path}"]`);
    await row.waitFor();
    await row.click();
  };
  const send = async () => {
    const before = prompts().length;
    await page.press(composer, "Enter");
    await until("it is sent", async () => prompts().length > before && (await page.inputValue(composer)) === "");
    const last = prompts().at(-1)!;
    return last.type === "prompt" ? { text: last.text, files: last.files } : undefined;
  };

  // Copy a message, send it, choose another file with this name, and paste.
  await open("one");
  await page.keyboard.type("Keep ");
  await pick("src/orders.ts");
  await page.keyboard.press("ControlOrMeta+a");
  await page.keyboard.press("ControlOrMeta+c");
  await page.keyboard.press("End");
  await send();
  await page.keyboard.type("Delete ");
  await pick("old/orders.ts");
  await page.keyboard.press("ControlOrMeta+v");
  const both = await send();
  check("a chip that was copied stands for its own file, or for none", both !== undefined && both.text.startsWith("Delete @old/orders.ts Keep @src/orders.ts") && isDeepStrictEqual(both.files, ["old/orders.ts", "src/orders.ts"]), both);

  // In another session, it is no chip.
  await open("two");
  await page.keyboard.press("ControlOrMeta+v");
  const other = await send();
  check("text from another session has no gap in it", other?.text === "Keep @src/orders.ts" && other.files === undefined, other);

  // Undo after it was sent.
  await page.keyboard.type("Keep ");
  await pick("src/orders.ts");
  await send();
  await page.keyboard.type("x");
  for (let i = 0; i < 6; i++) await page.keyboard.press("ControlOrMeta+z");
  const undone = await page.inputValue(composer);
  check("undo brings no chip back without its file", !undone.includes("\u00a0") || (await page.locator(".chips mark").count()) > 0, JSON.stringify(undone));
  await page.fill(composer, "");

  // The chip goes away when a letter follows, and its path with it.
  await page.keyboard.type("See ");
  await pick("src/orders.ts");
  await page.keyboard.press("Backspace");
  await page.keyboard.type("-old");
  const letter = await send();
  check("a letter behind a chip keeps the path", letter?.text === "See @src/orders.ts-old", letter);

  // The question about keys looks at the text of the field. This one is made up.
  const key = `ghp_${"aB3dE5fG7hJ9kL2mN4pQ6rS8tU1vW3xY5zA7".slice(0, 36)}`;
  server.files = [`${key}/orders.ts`];
  const before = prompts().length;
  await pick(`${key}/orders.ts`);
  await page.press(composer, "Enter");
  await until("it is sent, or ADE asks", async () => prompts().length > before || (await page.locator("dialog[open], [role=dialog]").count()) > 0);
  check("a key in the path of a file is asked about, as before", prompts().length === before, prompts().at(-1));
} catch (error) {
  check("the run finished", false, String(error));
} finally {
  await app?.close().catch(() => {});
  await server.stop();
  rmSync(folder, { recursive: true, force: true });
}
finish();
