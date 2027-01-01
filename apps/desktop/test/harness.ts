// What the end-to-end checks with an agent share.
import { existsSync, mkdirSync, mkdtempSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { _electron, type ElectronApplication, type Page } from "playwright-core";

export const root = resolve(import.meta.dirname, "../../..");
const argument = (name: string) => {
  const at = process.argv.indexOf(name);
  return at > 0 ? resolve(process.argv[at + 1]!) : undefined;
};
const target = argument("--target") ?? join(root, "target");
export const built = (name: string) => {
  const file = ["release", "debug"].map((kind) => join(target, kind, name)).find(existsSync);
  if (!file) throw new Error(`Build ${name} first`);
  return file;
};
/** Another folder with apps/desktop and packages/ui, built like in this one. */
const builtApp = argument("--app") ?? root;
export const shots = argument("--shots");
if (shots) mkdirSync(shots, { recursive: true });

/** Everything that a run writes. Remove it at the end. */
export const folder = mkdtempSync(join(tmpdir(), "ade-agent-"));
let failures = 0;
export function check(name: string, ok: boolean, detail: unknown = ""): void {
  if (!ok) failures++;
  console.log(`${ok ? "ok  " : "FAIL"} ${name} ${ok ? "" : typeof detail === "string" ? detail : JSON.stringify(detail)}`);
}
export const sleep = (ms: number) => new Promise((done) => setTimeout(done, ms));
export async function until(what: string, test: () => Promise<boolean>, timeout = 10_000): Promise<boolean> {
  const end = Date.now() + timeout;
  while (Date.now() < end) {
    if (await test()) return true;
    await sleep(25);
  }
  check(what, false, "it did not happen in time");
  return false;
}

/** Nobody has to see the windows. But Linux never draws a hidden one, so there they are shown, on the virtual screen of scripts/check.sh. */
export const windows: Record<string, string> = process.platform === "linux" ? {} : { ADE_WINDOW: "hidden" };

export async function launch(env: Record<string, string>): Promise<{ app: ElectronApplication; page: Page }> {
  const electron = (await import("electron")).default as unknown as string;
  const { ADE_URL, ADE_TOKEN, ADE_AGENTS, ADE_WINDOW, ...rest } = process.env;
  const app = await _electron.launch({
    executablePath: electron, args: [join(builtApp, "apps/desktop")],
    env: { ...(rest as Record<string, string>), ADE_BENCH: "1", ...windows, ADE_USER_DATA: join(folder, "user"), ADE_WORKTREES: join(folder, "worktrees"), ...env },
  });
  const page = await app.firstWindow();
  page.setDefaultTimeout(10_000);
  page.on("pageerror", (e) => check("no page errors", false, String(e)));
  await page.waitForFunction(() => window.__adeBench?.stats().connected, null, { timeout: 15_000 });
  return { app, page };
}
/** Makes the choices in the form of a new session. */
export async function chooseAgent(page: Page, id: string): Promise<void> {
  await page.click('[data-testid="new-session-agent"]');
  await page.click(`[data-testid="agent-choice"][data-value="${id}"]`);
}
export async function typeFolder(page: Page, path: string): Promise<void> {
  await page.click('[data-testid="folder"]');
  await page.fill('[data-testid="new-session-folder"]', path);
  await page.keyboard.press("Escape");
}
export async function signInFromForm(page: Page): Promise<void> {
  await page.click('[data-testid="new-session-agent"]');
  await page.click('[data-testid="new-session-sign-in"]');
}
/** The name of the agent in the form. */
export const chosenAgent = async (page: Page) => (await page.locator('[data-testid="new-session-agent"] .cut').textContent()) ?? "";

export const shot = async (page: Page, name: string) => { if (shots) await page.screenshot({ path: join(shots, `${name}.png`) }); };

export function finish(): never {
  console.log(failures === 0 ? "All checks passed" : `${failures} checks failed`);
  process.exit(failures === 0 ? 0 : 1);
}
