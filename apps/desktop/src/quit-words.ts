/** What the user reads before the app closes while agents work. `docs/chat.md` is the contract. */
export function quitWords({ working, goOn }: { working: number; goOn: number }): { message: string; detail: string } {
  const one = working === 1;
  const rest = working - goOn;
  const message = one ? "An agent is still working" : `${working} agents are still working`;
  const stops = one ? "It stops when you quit ADE" : "They stop when you quit ADE";
  if (goOn === 0) return { message, detail: `${stops}. Send ${one ? "it" : "each of them"} a message the next time.` };
  if (rest <= 0) return { message, detail: `${stops}, and ${one ? "goes" : "go"} on when you open it again.` };
  return { message, detail: `${stops}. ${goOn === 1 ? "1 of them goes" : `${goOn} of them go`} on when you open it again. ${rest === 1 ? "The other one waits" : "The others wait"} for a message.` };
}
