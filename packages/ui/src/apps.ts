import type { CodeHostKind } from "@ade/client";

// The apps that ADE has itself. See docs/apps.md.

export type App = { id: CodeHostKind; name: string; about: string; address: string; signIn: string; website: string; privacy: string; terms: string };

export const APPS: readonly App[] = [
  { id: "github", name: "GitHub", about: "Issues, pull requests and their checks", address: "github.com", signIn: "Through gh, or with an access token", website: "https://github.com", privacy: "https://docs.github.com/site-policy/privacy-policies/github-general-privacy-statement", terms: "https://docs.github.com/site-policy/github-terms/github-terms-of-service" },
  { id: "gitlab", name: "GitLab", about: "Issues, merge requests and their pipelines", address: "gitlab.com, or a server of your own", signIn: "Through glab, or with an access token", website: "https://about.gitlab.com", privacy: "https://about.gitlab.com/privacy/", terms: "https://about.gitlab.com/terms/" },
];
