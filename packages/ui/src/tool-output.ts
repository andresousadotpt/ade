import { showHidden } from "./hidden-characters.ts";

const LONGEST = 200_000;
export const shorten = (text: string): string => (text.length > LONGEST ? `${text.slice(0, LONGEST)}\n[${text.length - LONGEST} more characters]` : text);

/** The output of a command without its colours, and with everything else that is invisible made visible. */
export const readable = (text: string): string => showHidden(text.replace(/\u001B\[[0-9;?]*[ -/]*[@-~]/g, "").replace(/\r\n?/g, "\n").replace(/\n$/, "")).text;
