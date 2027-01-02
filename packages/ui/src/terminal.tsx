import type { AdeClient, TerminalHandlers } from "@ade/client";
import { FitAddon } from "@xterm/addon-fit";
import { WebglAddon } from "@xterm/addon-webgl";
import { Terminal as Xterm } from "@xterm/xterm";
import "@xterm/xterm/css/xterm.css";
import { useEffect, useRef } from "react";
import type { Shell } from "./app.ts";
import { client } from "./core.ts";
import { TerminalWriter } from "./terminal-writer.ts";

const THEME = {
  background: "#141414", foreground: "#ededed", cursor: "#ededed", selectionBackground: "#3a3a3a",
  black: "#222222", red: "#f2777a", green: "#4cc38a", yellow: "#e2a336", blue: "#6ea8fe", magenta: "#c39ae8", cyan: "#6cc7c7", white: "#d8d8d8",
};

const focus = new Map<number, () => void>();
export const focusTerminal = (id: number): void => focus.get(id)?.();

/** `connect` runs once, when the size is known. It opens the terminal on the server and returns its number. */
export type Connect = (cols: number, rows: number, handlers: TerminalHandlers) => number;

/** Draws one terminal of the server. What is in it lives in memory only. */
export function TerminalScreen({ from, connect }: { from: AdeClient; connect: Connect }) {
  const holder = useRef<HTMLDivElement>(null);
  const first = useRef(connect);
  useEffect(() => {
    const xterm = new Xterm({
      fontFamily: "Menlo, Consolas, 'DejaVu Sans Mono', monospace", fontSize: 12, scrollback: 2_000, theme: THEME, cursorBlink: false,
    });
    const fit = new FitAddon();
    xterm.loadAddon(fit);
    xterm.open(holder.current!);
    try {
      const webgl = new WebglAddon();
      // Without its context the addon draws nothing. xterm.js then goes back to page elements.
      webgl.onContextLoss(() => webgl.dispose());
      xterm.loadAddon(webgl);
    } catch (error) {
      console.warn("terminal without WebGL", error);
    }
    fit.fit();

    const { terminals } = from;
    const writer = new TerminalWriter((data, done) => xterm.write(data, done), (bytes) => terminals.ack(id, bytes));
    const id = first.current(xterm.cols, xterm.rows, {
      data: (bytes) => writer.push(bytes),
      exit: (code) => writer.afterwards(() => xterm.write(`\r\n[ended${code === null ? "" : ` with code ${code}`}]\r\n`)),
      restarted: () => {
        writer.restart();
        xterm.write("\x1bc[The connection was lost and ended this terminal. This is a new one.]\r\n");
      },
    });
    xterm.onData((data) => terminals.input(id, data));
    xterm.onResize(({ cols, rows }) => terminals.resize(id, cols, rows));
    const observer = new ResizeObserver(() => {
      // A hidden terminal has no size, and keeps the one it had.
      if (holder.current!.offsetWidth > 0) fit.fit();
    });
    observer.observe(holder.current!);
    focus.set(id, () => xterm.focus());
    xterm.focus();
    return () => {
      focus.delete(id);
      observer.disconnect();
      writer.dispose();
      terminals.close(id);
      xterm.dispose();
    };
  }, []);
  return <div ref={holder} className="pty-screen" />;
}

export default function Terminal({ shell: { id, sessionId, flood, command }, shown }: { shell: Shell; shown: boolean }) {
  const connect: Connect = (cols, rows, handlers) => {
    // A made-up session has no folder, and the shell then starts where it always did.
    const folder = client.sessions().find((s) => s.id === sessionId)?.folder;
    client.of(sessionId).terminals.open(id, flood ? "flood" : "shell", folder ? sessionId : undefined, cols, rows, handlers, command);
    return id;
  };
  return (
    <section className="pty" hidden={!shown} data-testid={`terminal-${id}`} aria-label={`Terminal ${id}`}>
      <TerminalScreen from={client.of(sessionId)} connect={connect} />
    </section>
  );
}
