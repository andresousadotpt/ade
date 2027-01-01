import type { CodeHostKind } from "@ade/client";

// The apps that ADE has itself. See docs/apps.md.

export type App = { id: CodeHostKind; name: string; about: string; address: string; signIn: string };

export const APPS: readonly App[] = [
  { id: "github", name: "GitHub", about: "Issues, pull requests and their checks", address: "github.com", signIn: "Through gh, or with an access token" },
  { id: "gitlab", name: "GitLab", about: "Issues, merge requests and their pipelines", address: "gitlab.com, or a server of your own", signIn: "Through glab, or with an access token" },
];
