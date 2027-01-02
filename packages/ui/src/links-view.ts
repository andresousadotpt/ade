import { keptSetting } from "./kept-setting.ts";

/** How the page with the links between servers looks. */
export const linksView = keptSetting<"map" | "list">("ade:links-view", (saved) => (saved === "list" ? "list" : "map"), (view) => view);
