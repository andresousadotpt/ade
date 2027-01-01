import type { Install, Tailnet } from "@ade/client";
import type { Counts } from "./server-words.ts";

// What the app says while it puts a server on another computer.

/** The port for other computers. The script uses the same. */
export const PORT = 41_830;

export const isBusy = (state: Install["state"]): boolean => state === "looking" || state === "working" || state === "reaching";

/** The computer in what the user typed for ssh: the last word that isn't an option or its value. */
function computerIn(host: string): string {
  const words = host.trim().split(/\s+/);
  if (words[0] === "ssh") words.shift();
  const found = words.find((word, i) => !word.startsWith("-") && !/^-[a-zA-Z]$/.test(words[i - 1] ?? "")) ?? "";
  return found.slice(found.indexOf("@") + 1);
}
const isNumbers = (computer: string) => /^[\d.]+$/.test(computer) || computer.includes(":");

/** "ade@hetzner-1.example.ts.net" is "hetzner-1". */
export function hostName(host: string): string {
  const computer = computerIn(host);
  return isNumbers(computer) ? computer : computer.split(".")[0]!;
}

/** Where the others will reach it. Its name in the tailnet counts everywhere, a name from the settings of ssh only here. */
export const addressFor = (host: string, tailnet: string | null): string => `http://${tailnet ?? computerIn(host)}:${PORT}`;

export const portOf = (address: string | null): number => Number(/:(\d+)$/.exec(address ?? "")?.[1] ?? PORT);

/** Why there is no list of computers. Undefined when there can be one. */
export function noTailnet(state: Tailnet["state"]): string | undefined {
  switch (state) {
    case "missing": return "Tailscale isn't on this computer, so ADE can't list your computers.";
    case "signed-out": return "Tailscale is signed out on this computer, so ADE can't list your computers.";
    case "stopped": return "Tailscale is off on this computer, so ADE can't list your computers.";
    case "unknown": return "Tailscale didn't say which computers there are.";
    case "ready": return "There is no other computer with Linux or macOS in your Tailscale network.";
  }
}

export const workHere = ({ running, waiting }: Counts): number => running + waiting;

/** "0.9.1" is older than "0.10". What isn't a version is never older. */
export function isOlder(version: string, than: string): boolean {
  const read = (text: string) => /^\d+(\.\d+)*$/.test(text) ? text.split(".").map(Number) : undefined;
  const [a, b] = [read(version), read(than)];
  if (!a || !b) return false;
  for (let i = 0; i < Math.max(a.length, b.length); i++) {
    const less = (a[i] ?? 0) - (b[i] ?? 0);
    if (less !== 0) return less < 0;
  }
  return false;
}
