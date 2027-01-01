import type { Count } from "@ade/client";
import { showHidden } from "./hidden-characters.ts";
import { many } from "./schedule-words.ts";
import { columnsOf, LEVELS, levelOf, monthColumns, NO_COLOR, squaresOf, storyOf, type WholeYear } from "./usage-words.ts";

// Draws a year in review as a picture. Nothing in it comes from another place, and it has no name that the user didn't
// turn on, apart from those of the agents.

/** In points. `scale` makes it sharp on every screen. The height fits what is in it. */
export const SIZE = { width: 1_200, scale: 2 } as const;
/** From no session to many. */
export const LEVEL_COLORS = ["#242424", "#4a4a4a", "#858585", "#bdbdbd", "#ffffff"] as const;
const EDGE = 64;
const [TEXT, DIM, BACK] = ["#fafafa", "#a0a0a0", "#141414"];
const MOST = 4;
const LISTS = 528;
const LINE = 28;

export type Picture = { all: WholeYear; year: number; now: number; colors: ReadonlyMap<string, string>; /** Whether their names are in it. */ projects: boolean; servers: boolean };

export function draw(canvas: HTMLCanvasElement, { all, year, now, colors, projects, servers }: Picture): void {
  const linesOf = (counts: readonly Count[], named: boolean) => (named ? Math.min(counts.length, MOST) + (counts.length > MOST ? 1 : 0) : 1);
  const height = LISTS + Math.max(linesOf(all.agents, true), linesOf(all.projects, projects), linesOf(all.servers, servers)) * LINE + EDGE;
  canvas.width = SIZE.width * SIZE.scale;
  canvas.height = height * SIZE.scale;
  const to = canvas.getContext("2d")!;
  to.setTransform(SIZE.scale, 0, 0, SIZE.scale, 0, 0);
  to.fillStyle = BACK!;
  to.fillRect(0, 0, SIZE.width, height);
  const words = (text: string, x: number, y: number, size: number, { color = TEXT!, weight = 400, most = SIZE.width - 2 * EDGE } = {}): number => {
    to.font = `${weight} ${size}px system-ui, sans-serif`;
    to.fillStyle = color;
    let shown = text;
    while (to.measureText(shown).width > most && shown.length > 1) shown = `${[...shown.replace(/…$/, "")].slice(0, -1).join("")}…`;
    to.fillText(shown, x, y);
    return to.measureText(shown).width;
  };
  const box = (x: number, y: number, width: number, height: number, color: string, round: number) => {
    to.fillStyle = color;
    to.beginPath();
    to.roundRect(x, y, width, height, round);
    to.fill();
  };
  const story = storyOf(all, year, now);
  words(`${year} in review`, EDGE, 84, 20, { color: DIM!, weight: 600 });
  words(story.title, EDGE, 146, 52, { weight: 600 });
  words(story.about, EDGE, 184, 20, { color: DIM! });

  // The days
  const squares = squaresOf(all, year, now);
  const step = (SIZE.width - 2 * EDGE) / columnsOf(squares);
  const top = 220;
  for (const { row, column, sessions, unknown } of squares) if (!unknown) box(EDGE + column * step, top + row * step, step - 4, step - 4, LEVEL_COLORS[levelOf(sessions)]!, 2);
  for (const { words: month, column } of monthColumns(year, squares)) words(month, EDGE + column * step, top + 7 * step + 16, 14, { color: DIM! });
  let x = EDGE;
  const levels = top + 7 * step + 50;
  x += words("Sessions in a day", x, levels, 14, { color: DIM! }) + 20;
  for (const [i, { words: level }] of LEVELS.entries()) {
    box(x, levels - 11, 13, 13, LEVEL_COLORS[i]!, 2);
    x += 20 + words(level, x + 20, levels, 14, { color: DIM! }) + 18;
  }

  // What stands out
  const facts = levels + 52;
  const wide = (SIZE.width - 2 * EDGE) / story.facts.length;
  for (const [i, [name, value]] of story.facts.entries()) {
    words(name, EDGE + i * wide, facts, 15, { color: DIM!, most: wide - 20 });
    words(value, EDGE + i * wide, facts + 25, 17, { most: wide - 20 });
  }

  // Who did it
  const third = (SIZE.width - 2 * EDGE) / 3;
  const list = (place: number, title: string, counts: readonly Count[], named: boolean, one: string, color?: (name: string) => string | undefined) => {
    const left = EDGE + place * third;
    words(title, left, LISTS, 17, { weight: 600 });
    if (!named) return void words(many(counts.length, one), left, LISTS + 32, 17, { color: DIM! });
    for (const [i, { name, sessions }] of counts.slice(0, MOST).entries()) {
      const y = LISTS + 32 + i * LINE;
      words(showHidden(name).text, left, y, 16, { color: DIM!, most: 116 });
      const length = Math.max(4, (sessions / counts[0]!.sessions) * (third - 210));
      box(left + 128, y - 11, length, 11, color?.(name) ?? NO_COLOR, 3);
      words(sessions.toLocaleString("en"), left + 136 + length, y, 16);
    }
    if (counts.length > MOST) words(`And ${counts.length - MOST} more`, left, LISTS + 32 + MOST * LINE, 14, { color: DIM! });
  };
  list(0, "Agents", all.agents, true, "agent", (name) => colors.get(name));
  list(1, "Projects", all.projects, projects, "project");
  list(2, "Servers", all.servers, servers, "server");
}
