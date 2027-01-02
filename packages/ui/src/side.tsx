import { memo, useRef, useSyncExternalStore, type KeyboardEvent, type PointerEvent } from "react";
import { panels } from "./app.ts";
import { clampWidth, sideWidth, WIDTHS, type Tool } from "./tools.ts";

const STEP = 24;

/**
 * One tool at a time beside the chat. Terminals stay in the page when they are hidden, because they keep
 * running. The width is the same for every session.
 */
export const Side = memo(function Side({ tool, sessionId, terminals, loaded }: { tool: Tool | undefined; sessionId: string | undefined; terminals: boolean; loaded: boolean }) {
  const { Agents, Browser, Diff, Files, SideChat, Terminals } = panels;
  const width = useSyncExternalStore(sideWidth.subscribe, sideWidth.get);
  const side = useRef<HTMLElement>(null);
  const from = useRef<{ x: number; width: number }>(undefined);

  // While it is dragged, only the style changes, and React has nothing to draw.
  const show = (next: number) => side.current!.style.setProperty("width", `${clampWidth(next)}px`);
  const keep = (next: number) => sideWidth.set(clampWidth(next));
  const down = (event: PointerEvent) => {
    event.currentTarget.setPointerCapture(event.pointerId);
    from.current = { x: event.clientX, width: side.current!.offsetWidth };
  };
  const move = (event: PointerEvent) => {
    if (from.current) show(from.current.width + from.current.x - event.clientX);
  };
  const up = () => {
    if (!from.current) return;
    from.current = undefined;
    keep(side.current!.offsetWidth);
  };
  const keyDown = (event: KeyboardEvent) => {
    const step = { ArrowLeft: STEP, ArrowRight: -STEP }[event.key];
    if (step === undefined) return;
    event.preventDefault();
    show(width + step);
    keep(width + step);
  };
  // Panels load after the first screen.
  if (!loaded || (!tool && !terminals)) return null;
  return (
    <aside ref={side} className="side" hidden={!tool} style={{ width }}>
      <div
        className="divider" role="separator" aria-orientation="vertical" aria-label="Width of the panel" aria-valuenow={width} aria-valuemin={WIDTHS.least} aria-valuemax={WIDTHS.most} tabIndex={0}
        onPointerDown={down} onPointerMove={move} onPointerUp={up} onPointerCancel={up} onKeyDown={keyDown}
      />
      {tool === "changes" && Diff && sessionId !== undefined && <Diff key={sessionId} sessionId={sessionId} />}
      {tool === "files" && Files && sessionId !== undefined && <Files key={sessionId} sessionId={sessionId} />}
      {tool === "agents" && Agents && sessionId !== undefined && <Agents key={sessionId} sessionId={sessionId} />}
      {tool === "browser" && Browser && sessionId !== undefined && <Browser key={sessionId} sessionId={sessionId} />}
      {tool === "side" && SideChat && sessionId !== undefined && <SideChat key={sessionId} sessionId={sessionId} />}
      {terminals && Terminals && <Terminals sessionId={sessionId} shown={tool === "terminal"} />}
    </aside>
  );
});
