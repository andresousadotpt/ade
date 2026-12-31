import { FitAddon } from "@xterm/addon-fit";
import { WebglAddon } from "@xterm/addon-webgl";
import { Terminal as Xterm } from "@xterm/xterm";
import "@xterm/xterm/css/xterm.css";
import { useEffect, useRef } from "react";
import { client, closeTerminal } from "./app.ts";
import { TerminalWriter } from "./terminal-writer.ts";

const THEME = {
  background: "#0d0d0d", foreground: "#d8d8d8", cursor: "#d8d8d8", selectionBackground: "#3a3a3a",
  black: "#222222", red: "#f2777a", green: "#4cc38a", yellow: "#e2a336", blue: "#6ea8fe", magenta: "#c39ae8", cyan: "#6cc7c7", white: "#d8d8d8",
};

export default function Terminal({ id, flood }: { id: number; flood: boolean }) {
  const holder = useRef<HTMLDivElement>(null);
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

    const { terminals } = client;
    const writer = new TerminalWriter((data, done) => xterm.write(data, done), (bytes) => terminals.ack(id, bytes));
    terminals.open(id, flood ? "flood" : "shell", xterm.cols, xterm.rows, {
      data: (bytes) => writer.push(bytes),
      exit: (code) => xterm.write(`\r\n[ended${code === null ? "" : ` with code ${code}`}]\r\n`),
      restarted: () => {
        writer.restart();
        xterm.write("\x1bc[The connection was lost and ended this terminal. This is a new one.]\r\n");
      },
    });
    xterm.onData((data) => terminals.input(id, data));
    xterm.onResize(({ cols, rows }) => terminals.resize(id, cols, rows));
    const observer = new ResizeObserver(() => fit.fit());
    observer.observe(holder.current!);
    xterm.focus();
    return () => {
      observer.disconnect();
      writer.dispose();
      terminals.close(id);
      xterm.dispose();
    };
  }, [id, flood]);
  return (
    <section className="pty" data-testid={`terminal-${id}`} aria-label={`Terminal ${id}`}>
      <div ref={holder} className="pty-screen" />
      <button type="button" aria-label={`Close terminal ${id}`} onClick={() => closeTerminal(id)}>×</button>
    </section>
  );
}
