# OpenBot: how the reference product works

Research date: 2026-12-31. Source: `github.com/openbot-hub/openbot`, commit `c5527c0991951bdf54c585ed8a8841068b379918`, plus public endpoints on `openbot.run`.

The whole repository is public. Paths below are relative to its root; a bare file name refers to a path given earlier or is unique in the repo. Nothing from it was installed or run, so this describes code and docs, not observed app behaviour. **[Inference]** marks a conclusion that the source does not state. Section 9 lists what was not verified.

## Short answers

- **The Apps catalogue is static data.** It is one JSON file per app in the repo, compiled into the app and also served as one public JSON document. It holds 269 entries, and 260 of them are remote HTTP MCP servers.
- **"Connect" is mostly MCP OAuth, run by OpenBot itself.** There is no broker such as Composio. It registers with DCR, or uses a CIMD document that it hosts. Google, Microsoft, GitHub and Meta Ads use clients that OpenBot registered.
- **Agents do not see OAuth tokens.** A loopback proxy adds them. API keys get weaker treatment: they are plain JSON in SQLite, and on some paths the agent process receives them.
- **Marketplace > Agents holds persona templates, not ACP agents.** The ACP registry is used, but in provider settings.
- **It supports several machines**, both as full remote servers and as "runners" that only execute the CLI.
- **The licence is noncommercial.** Do not copy code or catalogue files if the ADE could become commercial.

## 1. Product, stack, licence, layout

OpenBot is a local-first Electron app that runs a team of agents (Codex, Claude Code, Gemini, Grok and others) in one workspace (`README.md`). It also has mobile, web, browser extension and Obsidian clients. The company is Synthetify Labs.

| Area | Choice |
| --- | --- |
| App | TypeScript, Bun, electron-vite, SolidJS 2, Effect 4, SQLite through `node:sqlite` |
| Agents | `@agentclientprotocol/sdk` 1.9.0 (`package.json:790`), Codex App Server, Claude Agent SDK |
| Backend | Cloudflare Workers, D1 and R2 (`apps/auth-api`); a "Signal" service and TURN (`remote/`) |

| Path | Content |
| --- | --- |
| `src/{backend,main,preload,renderer}` | Desktop app and host |
| `packages/{ui,contracts,team-client,…}` | Shared UI, types and wire protocol |
| `marketplace/plugin-catalog` | Apps catalogue |
| `marketplace/production-catalog` | Curated agents and skills |
| `apps/*`, `remote/*` | Cloud services, mobile, web, messaging apps |
| `docs/architecture/*` | Detailed design docs, worth reading |

### Licence

The licence is **PolyForm Noncommercial 1.0.0** (`LICENSE`), with commercial licences sold separately (`NOTICE:1-7`). It is source-available, not open source.

- Personal and hobby use, including changes, is allowed only "without any anticipated commercial application". Copies must carry the terms and the "Required Notice:" lines.
- No separate licence was found for the catalogue data, so the JSON files fall under the same terms **[Inference]**.
- Vendor names and public MCP URLs are facts that can be collected again from vendor docs or the official MCP registry **[Inference, not legal advice]**. The written taglines, prompts and hints should not be copied.
- Vendor logos remain the vendors' trademarks.
- `packages/whatsapp/vendor/baileys` (MIT) and the upstream skills in the production catalogue have their own licences.

## 2. Marketplace > Apps

### Where the catalogue lives

1. Source: `marketplace/plugin-catalog/plugins/<slug>/plugin.json`. The file `marketplace/plugin-catalog/catalog.json` sets order and featured items.
2. `scripts/build-plugin-catalog.ts` validates it and generates a renderer module, a Worker module, an offline snapshot (`resources/plugin-catalog/`) and a mobile copy.
3. The Worker serves `GET https://openbot.run/v1/plugins/catalog`. Checked live: HTTP 200 with no auth, 372,401 bytes, 269 plugins, 5-minute cache, and the catalogue hash as ETag.
4. The host fetches it at start and every 6 hours, retries after 30 minutes, and merges it over the bundled copy (`src/main/plugin-catalog-service.ts:20-140`; `docs/architecture/skills-and-plugins.md:406-412`).

A merge to `main` therefore updates the catalogue without an app release. The decoder drops entries it cannot read (`packages/contracts/src/plugin-catalog.ts`). The document has no signature and relies on HTTPS (`docs/plugin-distribution.md:140`). Community app submissions are out of scope (`docs/plugin-distribution.md:13-22`).

### Size

| Category | Entries |
| --- | --- |
| productivity | 78 |
| coding | 44 |
| data-analytics | 41 |
| research | 28 |
| design | 25 |
| other | 21 |
| automation | 20 |
| documents | 12 |
| **Total** | **269** |

| Property | Count |
| --- | --- |
| Transport | http 260, stdio 9 |
| Auth | sign-in 234, none 15, key 14, sign-in or key 5, local steps 1 |

The stdio entries are Airtable, Apple apps, Brave Search, Firecrawl, Hevy, HubSpot, Obsidian, Paper and Resend. Some `npx` packages have no pinned version, for example `airtable-mcp-server`.

**Not every tile is in the catalogue.** These are written in code:

- Eight connectors: Slack, Discord, Telegram, WhatsApp, GitHub, 1Password, Bitwarden, Proton Pass (`packages/ui/src/features/connectors/connectors.ts:9-18`, `connector-catalog.tsx:22-71`).
- Outlook Mail, Outlook Calendar and Google Search Console (`packages/contracts/src/built-in-mcp-plugins.ts`), T3 Code (`src/renderer/src/features/settings/t3-code-app.ts:46`) and X (`marketplace-controller.ts:1018-1031`).

This explains the screenshot. Productivity 88 equals 78 catalogue entries, 7 connectors, X and 2 Outlook apps **[Inference: the sum matches exactly]**. Documents 12, Design 25 and Research 28 match the catalogue directly.

### Schema

Types: `packages/ui/src/features/settings/marketplace-plugins.ts:5-107`. Auth flows: `packages/contracts/src/mcp-connect-flows.ts:3-41`.

```text
plugin
  slug, name, tagline, description, category, creatorName, iconUrl, version
  prompts[]            1 to 8 example prompts {id, text}
  apps[1]              exactly one {id, name, description, iconUrl, server, macAutomation?}
    server             {name, transport: http|stdio, url | command+args+env, earlierUrls?, auth[]?}
      auth[]           kind: link   OAuth sign-in
                       kind: key    fields[] {id, label, header|env, prefix?, placeholder?, hint?, url?, optional?}, docsUrl
                       kind: local  steps[], note, docsUrl
  skills[]             must be empty today
  websiteUrl, privacyPolicyUrl, termsUrl
```

The build rejects secret-looking values, non-HTTPS remote URLs and unknown categories (`scripts/build-plugin-catalog.ts:238-463`). The schema has no tool list, trust level or popularity for apps.

### Sample entries

Server part only, as stored:

```json
{"name":"linear","transport":"http","url":"https://mcp.linear.app/mcp","auth":[{"id":"linear-oauth","kind":"link","label":"Sign in"}]}
```

```json
{"name":"hubspot","transport":"stdio","command":"npx","args":["-y","@hubspot/mcp-server@0.4.0"],"auth":[{"id":"hubspot-key","kind":"key","label":"Service key","fields":[{"id":"token","label":"Service key","env":"PRIVATE_APP_ACCESS_TOKEN","hint":"…"}],"docsUrl":"https://developers.hubspot.com/…","docsLabel":"Create a key"}]}
```

```json
{"name":"figma-desktop","transport":"http","url":"http://127.0.0.1:3845/mcp","auth":[{"id":"figma-desktop","kind":"local","label":"Figma desktop app","steps":["Open the Figma desktop app and sign in. …","Open a design file from a team project, not from Drafts.","Press ⌘K …, and turn on \"Enable desktop MCP server\".","Keep Figma open while agents use it."],"docsUrl":"https://developers.figma.com/…"}]}
```

| App | Server | Auth |
| --- | --- | --- |
| Notion | `https://mcp.notion.com/mcp` | sign-in |
| Gmail | `https://gmailmcp.googleapis.com/mcp/v1` | sign-in, OpenBot's Google client |
| Composio | `https://connect.composio.dev/mcp` | sign-in, or header `x-consumer-api-key` |
| Paper | stdio `~/.paper/bin/paper mcp` | none |
| Paper Cloud | `https://mcp.paper.design` | sign-in |

### Icons

Catalogue icons are hotlinked vendor URLs: App Store artwork, site assets and GitHub avatars. The desktop shows a puzzle icon when one fails (`packages/ui/src/features/marketplace/PluginIcon.tsx:4-17`), and its CSP allows any `https:` image (`src/main/content-security-policy.ts:21`). The phone uses a caching proxy, `https://openbot.run/plugins/icon/<slug>`. Connector logos are inline tiles (`packages/ui/src/features/settings/brand-marks.tsx`).

### Quality check

`scripts/mcp-catalog-smoke.ts` contacts the live servers. A sign-in entry must publish OAuth metadata, support DCR or CIMD, and list PKCE S256. Otherwise it is refused, because each user would need to register an OAuth app (`docs/architecture/integrations.md:463-474`). The check never registers a client.

## 3. What "Connect" does

A dialog is chosen by auth kind (`McpConnectDialog.tsx:30-113`). The app is saved only after a live test passes (`packages/ui/src/features/settings/McpConnectShell.tsx:55-82`; `src/backend/agent/mcp-gateway.ts:635-694`).

| Type | What happens |
| --- | --- |
| MCP OAuth | Browser sign-in, loopback callback, token kept on the host |
| API key | Password fields mapped to headers or env, with a "Get a key" link (`McpKeyDialog.tsx:19-115`) |
| stdio | Command runs on the host; keys go in as env |
| Google apps | Google's own MCP servers with OpenBot's verified OAuth client |
| Outlook | Built-in MCP server over Microsoft Graph with OpenBot's public client (`integrations.md:776-824`) |
| GitHub | GitHub App device flow, then GitHub's MCP server plus `gh` and git credentials (`src/main/github-connector-service.ts`) |
| Slack, Discord | OAuth install of one shared OpenBot app; events pass through OpenBot's cloud |
| Telegram | One-use link to the shared bot, valid 15 minutes; no user bot token |
| WhatsApp | Pasted key for the official WhatsApp Agent Platform, or an unofficial linked device by QR or pairing code |
| 1Password | `op` CLI creates a shared vault and a read-only service account, or the user pastes a token |
| Bitwarden | `bw` CLI session; items limited to one shared folder |
| Figma desktop | Setup steps, then a test against the local URL |
| Paper desktop | Runs the CLI that Paper installs |
| Apple apps | stdio server plus the macOS Automation prompt |

### OAuth client registration

Code: `src/backend/mcp-oauth-provider.ts` (client selection near `:1385-1420`, `:1613` and `:1898-1921`). The order is:

1. A sign-in app that the user saved (client ID, secret, scope).
2. A built-in client. Only Meta Ads is in this list (`:105-113`).
3. DCR, when the server has a registration endpoint.
4. CIMD, when there is no such endpoint, or when DCR is refused and the server supports CIMD.

The CIMD document is `https://openbot.run/oauth/mcp-client.json` (`:87`; checked live). It is a native public client with no secret. The callback listens on `127.0.0.1:28417` (`:95`).

Three lessons from this file:

- **Real servers differ a lot.** There are hard-coded lists for vendors that accept only loopback, only `localhost`, only one callback path, or no loopback at all (`:137-169`).
- **Some vendors accept only approved apps**: GoDaddy, Xero and MongoDB Atlas (`packages/contracts/src/known-apps-only-mcp.ts:6`).
- **Multiple accounts** on one server use an `#account-<id>` URL fragment as the key (`integrations.md:84-100`).

### Google

This is the one place where a cloud service is part of the token flow. OpenBot's Signal service holds the client secret and performs the code exchange and refresh. Tokens stay on the host and MCP traffic goes straight to Google. It needs an OpenBot account, but a user can save their own Google OAuth app instead (`integrations.md:574-600`). OpenBot also applies quotas and credits (`integrations.md:626-700`).

### Messaging channels are not tools

Slack, Discord, Telegram and WhatsApp are **inbound channels**: people message an agent from there (`docs/messaging.md`). Connecting one also sets up an agent that answers. They only share the Apps shelf. Their design depends on OpenBot's cloud, except for WhatsApp.

### Password managers are not tools either

They fill browser logins. The agent can list logins and request a fill, but does not receive the password. The Bitwarden folder limit is enforced by OpenBot, not by Bitwarden (`skills-and-plugins.md:199-214`).

### Add custom

Form: `src/renderer/src/features/servers/McpServerForm.tsx:275-729`. Contract: `packages/contracts/src/ipc-mcp-servers.ts:15-38`.

- **stdio:** command, arguments, env, env passthrough, working directory.
- **HTTP:** URL, headers, optional sign-in app. There is no separate SSE option.
- It has Test connection and Sign in.
- Install links (`openbot://mcp/install?name&config=<base64>`) accept only HTTP servers, refuse credentials, and always ask for confirmation (`packages/contracts/src/mcp-install-links.ts:24-105`).

## 4. Credentials, delivery and permissions

### Storage

| Secret | Storage |
| --- | --- |
| OAuth tokens, connector tokens | Files encrypted with Electron `safeStorage`; without a keyring, AES-256-GCM with a key file (`src/main/secret-storage-cipher.ts:42-166`) |
| **MCP API keys (env, headers)** | **Plain JSON in SQLite** (`src/backend/mcp-server-store.ts:160-192`); the database file is mode 0600 (`src/backend/database/database-core.ts:129`) |
| GitHub credentials for CLI use | Plain files, mode 0600 |
| Provider sign-ins (Claude, Codex) | Left with each CLI |

### Delivery to agents

SQLite is the source of truth. OpenBot does not write `.mcp.json` or CLI config; it passes servers when a session starts (`skills-and-plugins.md:117`). `src/backend/mcp-provider-shapes.ts` builds one shape per provider: Claude (`:465-497`), ACP `session/new` (`:597-661`), Codex (`:832-873`).

- **OAuth servers go through a loopback proxy** (`src/backend/mcp-oauth-proxy.ts`; `integrations.md:156-193`). The URL is `http://127.0.0.1:<port>/mcp/<route>/<agent>` with a separate bearer per route and agent. The proxy adds the real token, and refreshes and retries once on a 401.
- **Key-based servers do not use that proxy** (`mcp-gateway.ts:418-427`; `mcp-provider-shapes.ts:910-916`). Many pass through a second kind of loopback relay instead, which exists to filter tools and page long results. It has its own bearer, so it also hides the key (`src/backend/mcp-tool-filter-relay.ts:49-54,180`; `mcp-stdio-relay.ts:754`).
- **That second relay is not a guarantee.** Codex gets stdio servers directly, with the secret in env (`mcp-provider-shapes.ts:850-857`). If a relay fails to start, Claude gets the original server entry (`claude-client.ts:6777-6791`). Which ACP agents get a stdio relay depends on the agent (`acp-client.ts:10650-10660`).
- ACP agents without HTTP MCP support get a stdio forwarder, which receives the headers in an env variable (`mcp-provider-shapes.ts:562-576`).
- OpenBot's own tools come from one `openbot` MCP server that exposes a few tools and `tool_search`, `tool_describe` and `tool_call` for the rest (`src/backend/agent/tool-catalog.ts`). This keeps the context small.

### Scoping

- Each server has a list of allowed agents. The default, `null`, means **every agent, including new ones** (`src/main/mcp-access-store.ts:153-157`; `integrations.md:120-140`). A change starts new provider sessions.
- Team members and roles have `none`, `use` or `manage`.
- **There is no access control per tool.** The docs list it as not covered (`integrations.md:138`).
- Each agent has a general level: Full access, Ask first, or Workspace only (`packages/contracts/src/ipc-agent-admin.ts:46-70`).
- The docs say GitHub scoping is not a security boundary (`skills-and-plugins.md:374-392`).

## 5. Marketplace > Agents and Skills

### Agents

An entry is a **template**: name, title, instructions, avatar, pinned skill versions and routines (`packages/contracts/src/ipc-marketplace-agents.ts:24-56`). The user picks the model and provider separately.

Listings come from the cloud API (`/v1/marketplace/agents`, with D1 and R2) and include reviewed community submissions. The curated set has 28 agents and 42 skills (`marketplace/production-catalog/catalog.json`). Install and update roll back on failure and keep skills that the user changed (`src/main/agent-marketplace-service.ts:149-301`).

### ACP and the ACP registry

ACP drives most providers, including Gemini, Cursor, Copilot, OpenCode and Grok. Codex uses its App Server and Claude its SDK.

The registry is in **provider settings** (`packages/ui/src/features/custom-providers/AcpRegistrySettings.tsx`). It reads `https://cdn.agentclientprotocol.com/registry/v1/latest/registry.json` (`src/main/acp-registry-catalog.ts:5`). Install works like this (`src/main/acp-registry-install.ts:87-192`, `acp-registry.ts:145-303`):

1. Choose binary, npx or uvx for the platform.
2. Install into a new version folder. Check the SHA-256 when the registry gives one, and pin exact npm versions.
3. Reject unsafe archive paths and executables outside the folder.
4. Start the agent and check that it answers ACP `initialize`.
5. Activate it, and keep a way back to the earlier version.

Users can also add a custom ACP agent with a command, arguments and env.

### Skills

Skills follow the Agent Skills format. Sources are the marketplace, a GitHub link pinned to a commit (`src/main/github-skill-source.ts:36-230`), or local folders. OpenBot copies each skill to `.agents/skills/<slug>` and `.claude/skills/<slug>` in the agent's workspace. A lock file with hashes drives the states installed, update available, modified and needs repair (`packages/contracts/src/ipc-skills.ts:25`). GitHub skills show a "not reviewed" warning.

## 6. Servers and hosts

There are two separate models.

| | Remote server | Runner |
| --- | --- | --- |
| Role | Full OpenBot host with its own database, agents and apps | Executes the CLI only; the home computer keeps all data |
| Providers | All | Claude and Codex only |
| Link | WebRTC through Signal, encrypted WebSocket relay as fallback | SSH tunnel, else WebRTC |
| App tokens | On that server | Never sent; app tools run at home |
| Chosen by | Server switcher | Agent or thread |

- **Pairing:** the app shows an install command with a one-time claim. It works once, for 15 minutes, and the service stores only its hash (`docs/self-hosted-server.md:114-123`). The claim goes through stdin so that `sudo` does not log it (`scripts/install-server.sh:38-42`). Pairing needs an OpenBot account.
- **Lost links:** the runner journals output with sequence numbers, so a run continues while the home is offline. The home retries for 24 hours (`docs/architecture/runners.md`, "A run outlives the link and the home").
- **Remote sign-in:** the page opens on the user's computer, which forwards the callback to the host. Pasting the final address is the fallback (`integrations.md:203-352`).
- Paid hosted servers and Docker are also supported.

## 7. UI details

### Worth copying

- **Navigation:** Apps, Agents and Skills on the left, then "Your apps" with a warning mark on anything that needs attention (`MarketplaceNav.tsx:18-101`).
- **Browse:** groups by category, six per group, with a count and "See all" (`MarketplaceBrowse.tsx:20,146-162`). An empty search offers matches in the other tabs.
- **Rows:** the row opens the detail page and the button connects (`MarketplaceCards.tsx:120-143`). The label changes to Reconnect or Sign in again.
- **Detail page:** status, example prompts, accounts, agents with access, vendor links, and Disconnect in a separate area (`MarketplaceAppPage.tsx:76-288`).
- **Dialogs:** they say where the secret is kept, offer "Use an API key instead", allow copying the sign-in link, and show errors in place.

### Worth avoiding

- One "Connect" label for tools, messaging channels, password managers and local setup steps. Channels and password managers sit in Productivity.
- Sharing a new connection with every agent without asking.
- No view of the tools an app exposes, before or after connecting.
- Hotlinked icons, which tell vendors when the marketplace is opened and break over time **[Inference]**.

## 8. Recommendations for the ADE

These are judgements based on the findings above.

### Copy (the idea, written from scratch)

1. A static JSON catalogue in the repo, bundled with the app and refreshed over HTTP with an ETag.
2. Four auth cases as data: none, sign-in, key, local steps. This covers all 269 entries with three dialogs.
3. Test the connection before saving it.
4. A loopback MCP proxy with a separate bearer per agent.
5. The catalogue smoke check for DCR or CIMD and PKCE.
6. ACP registry install in a staging folder, with an `initialize` check before activation.
7. Skills with a hash lock file, and GitHub sources pinned to a commit.
8. The runner rule: remote machines execute, app credentials stay at home.

### Adapt

1. **Send every app through one proxy**, including key-based and stdio servers, and fail closed if it cannot start. Agents then never receive app secrets, and one place can log and filter calls.
2. **Keep all secrets in the OS keychain** and store only references in the database.
3. **Ask which agents get access at connect time**, and add allow, ask or deny per tool in the proxy.
4. **Put ACP registry agents in Marketplace > Agents**, since the ADE is ACP-first. Templates can come later as a separate type.
5. **Split Apps into tools, channels and credentials.**
6. **Registration:** support DCR, a user-supplied client, and a CIMD document on a stable HTTPS URL that the developer controls.
7. **Google:** start with the user's own OAuth client. That avoids a token service and Google's app verification **[Inference]**.
8. **Channels:** use the user's own bot tokens with outbound connections, such as Slack Socket Mode or Telegram long polling. OpenBot does not do this, so it needs its own research.
9. **Servers:** start with SSH runners. They need no account or relay service.
10. Cache icons locally or bundle them, and pin every stdio package version.

### Skip

- Cloud accounts, Signal, TURN, billing, credits and shared bots.
- The Google token service and the unofficial WhatsApp client.
- Community submissions and moderation.
- Vendor workarounds, until a wanted app fails.
- A large catalogue at launch. About 20 to 30 tested apps plus "Add custom" is enough for one user **[Inference]**.

## 9. Not verified

- Which relay path each provider takes in practice. The code has many provider-specific branches, and only the main ones were read.
- The app was never run, so UI and dialog behaviour come from code and text files.
- No OAuth sign-in was tried and no catalogue MCP server was contacted. Counts of auth types are what the catalogue declares.
- The screenshot's Productivity count of 88 is explained by arithmetic, not by running the app.
- Whether anything beyond file permissions protects the SQLite file. No database encryption was found.
- The cloud services were read as source only. The live deployment may differ, apart from the public catalogue, CIMD document, icon proxy and marketplace lists, which responded.
- `docs/plugin-distribution.md:203` says Codex accepts stdio servers only, but `src/backend/mcp-provider-shapes.ts:859-870` handles HTTP. The doc looks stale, and other docs may be too.
- Line numbers apply to the commit above only. In long files some point to the start of the relevant area.
