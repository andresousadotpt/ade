import type { Missing, ModelRun, Permission, SavedSetup } from "@ade/client";

// What a setup and the choices beside it are in the form for a new session. setups.ts does the work.

/** What is missing, and what the user has to change for it. `server`: it can't be asked. */
export type Gap = Omit<Missing, "what"> & { what: Missing["what"] | "server" };
export type Chosen = {
  setup: SavedSetup | null;
  permission: Permission;
  /** Null for all. */
  apps: string[] | null;
  /** What those of a setup are called on the server. It is never what the setup says. */
  appNames: string[] | null;
  variables: string[];
  missing: Gap[];
  /** The setup and the server that `missing` is from. */
  looked: string;
  /** More models that get the same task. */
  others: ModelRun[];
};
export const NOTHING: Chosen = { setup: null, permission: "ask", apps: null, appNames: null, variables: [], missing: [], looked: "", others: [] };
