import type { Shared, SharedItem } from "@ade/client";
import { COLOURS } from "./project-colours.ts";

// The settings that all servers share, as docs/settings.md says. Another computer, or a newer ADE, can have written
// anything, so each of these takes only what it knows.

type Items = Shared["items"];
const isObject = (value: unknown): value is Record<string, unknown> => value !== null && typeof value === "object" && !Array.isArray(value);

export const settingOf = (items: Items, name: string): SharedItem | undefined => items?.find(({ item }) => item === `setting/${name}`);

/** Anything else than a clear yes is a no. */
export const readEdits = (content: unknown): "setup" | "never" => (content === undefined || content === "setup" ? "setup" : "never");

/** The same: what was cut off by a restart goes on, or waits for the user. */
export const readAfterRestart = (content: unknown): "go-on" | "wait" => (content === undefined || content === "go-on" ? "go-on" : "wait");

/** What a limit ended waits for the user, or goes on by itself when the limit ends. Only a clear yes is one. */
export const readAfterLimit = (content: unknown): "go-on" | "wait" => (content === "go-on" ? "go-on" : "wait");

/** How a session with an agent begins. */
export function readBegin(content: unknown): Record<string, string> {
  if (!isObject(content) || !isObject(content.options)) return {};
  return Object.fromEntries(Object.entries(content.options).filter((one): one is [string, string] => typeof one[1] === "string"));
}

export const MOST_COLOURS = 300;
export function readSharedColours(content: unknown): Map<string, number> {
  if (!isObject(content)) return new Map();
  return new Map(Object.entries(content).filter((one): one is [string, number] => Number.isInteger(one[1]) && (one[1] as number) >= 0 && (one[1] as number) < COLOURS).slice(0, MOST_COLOURS));
}

export type Limits = { hours: number | null; cost: { amount: number; currency: string } | null };
export const NO_LIMITS: Limits = { hours: null, cost: null };
export const MOST = { hours: 1_000, cost: 1_000_000 };
const isHours = (value: unknown): value is number => Number.isInteger(value) && (value as number) >= 1 && (value as number) <= MOST.hours;
const isAmount = (value: unknown): value is number => typeof value === "number" && value >= 1 && value <= MOST.cost;
const isCurrency = (value: unknown): value is string => typeof value === "string" && /^[A-Za-z0-9]{1,10}$/.test(value);

/** Undefined when a server can't read it either, and then there is no limit. */
export function readLimits(content: unknown): Limits | undefined {
  if (content === undefined) return NO_LIMITS;
  if (!isObject(content)) return undefined;
  const { hours = null, cost = null, ...more } = content;
  if (Object.keys(more).length > 0 || (hours !== null && !isHours(hours))) return undefined;
  if (cost === null) return { hours, cost };
  if (!isObject(cost) || Object.keys(cost).length !== 2 || !isAmount(cost.amount) || !isCurrency(cost.currency)) return undefined;
  return { hours, cost: { amount: cost.amount, currency: cost.currency } };
}

export const hoursOf = (text: string): number | undefined => (isHours(Number(text)) && /^\d+$/.test(text.trim()) ? Number(text) : undefined);
export const costOf = (amount: string, currency: string): Limits["cost"] | undefined => (isAmount(Number(amount)) && isCurrency(currency) ? { amount: Number(amount), currency } : undefined);
