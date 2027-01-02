import type { Processes, Server, Tailnet } from "@ade/client";
import { useEffect, useState } from "react";
import { client } from "./core.ts";
import { words } from "./page.tsx";
import { usedAddress, viaTailscale } from "./server-words.ts";

// What the page of a server asks for while it is open.

const LOOK_EVERY = 5_000;
const TAILNET_EVERY = 60_000;

/** The memory of its sessions and its ports, again and again. `problem` is there until the next answer. */
export function useProcesses({ key, state }: Server): { processes: Processes | undefined; problem: string } {
  const [processes, setProcesses] = useState<Processes>();
  const [problem, setProblem] = useState("");
  useEffect(() => {
    if (state !== "ready") return;
    let on = true;
    let timer: ReturnType<typeof setTimeout>;
    const look = async () => {
      try {
        // Nobody reads it while the window is hidden.
        const next = document.visibilityState === "visible" ? await client.at(key).processes() : undefined;
        if (on && next) {
          setProcesses(next);
          setProblem("");
        }
      } catch (error) {
        if (on) setProblem(words(error));
      }
      if (on) timer = setTimeout(() => void look(), LOOK_EVERY);
    };
    void look();
    return () => {
      on = false;
      clearTimeout(timer);
    };
  }, [key, state]);
  return { processes: state === "ready" ? processes : undefined, problem };
}

/** What Tailscale says on this computer. Only asked when one of these servers is reached through it. */
export function useTailnet(servers: readonly Server[]): Tailnet | undefined {
  const [tailnet, setTailnet] = useState<Tailnet>();
  const ready = servers.filter(({ state, address, machine }) => state === "ready" && viaTailscale(usedAddress({ address, machine }))).map(({ key }) => key).join();
  useEffect(() => {
    if (ready === "") return;
    let on = true;
    const look = () => {
      if (document.visibilityState === "visible") client.home.tailnet().then((next) => on && setTailnet(next), () => on && setTailnet(undefined));
    };
    look();
    // The way there can change, such as to one through a relay.
    const timer = setInterval(look, TAILNET_EVERY);
    return () => {
      on = false;
      clearInterval(timer);
    };
  }, [ready]);
  return tailnet;
}
