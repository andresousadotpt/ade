# What sits behind the "Connect" button

Research date: 31 December 2026. Facts carry a source link. Lines marked **[Inference]** are my own reasoning. Section 9 lists what I could not verify.

## 1. The answer

"Connect" is not one mechanism. It is one button in front of three different kinds of thing:

| Kind | What it gives the agent | Examples from the screenshot |
| - | - | - |
| **Tools** | Actions the agent can call: search Drive, create a Linear issue | Google Drive, Docs, Sheets, Slides, Coda, Craft, Canva, Figma, Paper, Higgsfield, Sunra |
| **Channels** | A way for people to message and start an agent from outside the app | Slack, Discord, Telegram, WhatsApp |
| **Credential providers** | Logins the agent can use without seeing them | 1Password, Bitwarden |

The screenshot already mixes them. Its Slack row says "Mentions and direct messages in ...", which describes a channel. Its 1Password row says "Sign in to sites with logins you sha...", which describes a credential provider. Slack can be both a channel and a set of tools, and those are two separate connections with different tokens.

**Recommendation in short**

1. Build the app as an MCP client, with one connection broker (an "MCP gateway") inside its local background process. The broker holds every credential. Agents only ever receive a local address and a short-lived session token.
2. Make "remote MCP server + OAuth" the default path. No per-vendor registration is needed for most developer and productivity apps. Of 40 vendor endpoints I checked, 27 advertise self-service client registration with no vendor gate that I found.
3. Host one small JSON file at a public HTTPS address (a Client ID Metadata Document). It replaces most per-vendor registration.
4. For Google, Slack, GitHub and a few others, ship a guided "use your own app" setup. For one user this is a one-time task per vendor.
5. Treat Slack, Discord, Telegram and WhatsApp messaging as a separate feature, built later, with its own flow.
6. Do not use a hosted token broker as the base. Three of the main ones reported security incidents or precautionary resets in 2026.

## 2. The options behind "Connect"

| # | Mechanism | What the user does | What you must have | Good for | Main drawback |
| - | - | - | - | - | - |
| 1 | Remote MCP server, OAuth | Signs in and approves in the browser | A client identity (section 3) | Notion, Linear, Sentry, Atlassian | Some vendors gate which clients may connect |
| 2 | Remote MCP server, API key in a header | Pastes a key | Nothing | GitHub (personal access token), Linear (API key) | Long-lived secrets, often broad |
| 3 | Local stdio MCP server, secrets in environment variables | Approves a command, pastes a key | A runtime such as Node or Python | Vendors with no remote server | Runs arbitrary code as the user |
| 4 | Native OAuth app + vendor API | Signs in | A registered app per vendor, plus tools you write and maintain | Cases where MCP tools are missing or poor | Most work per app |
| 5 | Messaging bot or channel | Creates a bot, pastes a token, then pairs an account | An always-running listener | Slack, Discord, Telegram, WhatsApp | Inbound text from others can steer an agent |
| 6 | Local desktop app's MCP server | Opens the desktop app | App detection | Figma desktop, Paper Desktop | Works only on the same machine, only while the app runs |
| 7 | CLI + skill | Logs in through the CLI | The CLI on the agent's machine | `gh`, `op`, cloud CLIs | The agent's shell gets the CLI's full access |

Notes:

- The MCP spec applies its OAuth flow to HTTP servers only. Stdio servers "SHOULD NOT" use it and should read credentials from the environment ([authorization spec](https://modelcontextprotocol.io/specification/latest/basic/authorization)).
- Figma's desktop server is `http://127.0.0.1:3845/mcp`. It needs the desktop app and a Dev or Full seat on a paid plan, and cannot write to the canvas ([Figma docs](https://developers.figma.com/docs/figma-mcp-server/local-server-installation/)).
- Paper Desktop now installs a stdio command (`paper mcp`). The older `http://127.0.0.1:29979/mcp` address still works while a file is open. Paper also has a remote server at `https://mcp.paper.design` with sign-in ([Paper docs](https://paper.design/docs/mcp)). That explains the two Paper rows in the screenshot.
- **[Inference]** Option 7 is often the cheapest for a coding agent, because the user already has the CLI logged in. It bypasses every permission rule in your app, so show it as "available through the CLI", not as "connected".

### Channels are different from tools

A tool connection is outbound: the agent decides to call it. A channel is inbound: a message arrives, and your app decides which agent, project and permissions it gets. You need a listener, a routing rule, and an allowlist of senders.

| App | How to receive messages without a public server | Setup | Limits |
| - | - | - | - |
| Slack | Socket Mode, a WebSocket with no public request URL ([docs](https://docs.slack.dev/apis/events-api/using-socket-mode/)) | Create an app. A link can prefill it from a manifest ([docs](https://docs.slack.dev/app-manifests/configuring-apps-with-app-manifests)) | Socket Mode apps cannot be in the public Marketplace. Bot scopes cannot be requested through a desktop redirect ([docs](https://docs.slack.dev/authentication/using-pkce/)) |
| Discord | Gateway WebSocket ([docs](https://docs.discord.com/developers/events/gateway)) | Create an app and bot, paste the token, invite the bot | Message text needs a privileged intent, except in direct messages and mentions |
| Telegram | Long polling with `getUpdates` ([docs](https://core.telegram.org/bots/api)) | Create a bot in BotFather, paste the token ([docs](https://core.telegram.org/bots/features)) | Bots in groups see limited messages by default (privacy mode) |
| WhatsApp | See below | See below | High policy risk |

**WhatsApp has no safe one-click option today.**

- Business Platform: Meta's terms allow general-purpose assistants from "AI Providers" only where Meta is legally required to allow them ([Meta](https://developers.facebook.com/documentation/business-messaging/whatsapp/pricing/ai-providers)).
- Personal account agents: WhatsApp launched API-key agents for personal accounts in 2026 ([terms](https://www.whatsapp.com/legal/third-party-agents-terms)). A secondary source, checked in mid-December, reports that WhatsApp's help page now says adding new agents "is no longer supported" ([Spur](https://www.spurnow.com/en/blogs/whatsapp-third-party-ai-agents)). I could not read that help page myself.
- Linked device: projects such as OpenClaw link through WhatsApp Web with a QR code and an unofficial library ([OpenClaw docs](https://docs.openclaw.ai/channels/whatsapp)). WhatsApp says automated messaging and modified clients can get an account banned ([WhatsApp](https://faq.whatsapp.com/361005896189245/)).

OpenClaw is the best existing model for channel setup. Unknown senders get a pairing code that the owner must approve, and allowlists control who can message ([Telegram](https://docs.openclaw.ai/channels/telegram), [WhatsApp](https://docs.openclaw.ai/channels/whatsapp)).

### Credential providers

- 1Password states it "will not use MCP to expose raw credentials or secrets" ([1Password](https://1password.com/blog/where-mcp-fits-and-where-it-doesnt)). Its agent login feature fills credentials through its browser extension, with a person's approval.
- Bitwarden has an official MCP server. It is local only and gives the assistant access to vault items ([Bitwarden](https://bitwarden.com/blog/bitwarden-mcp-server/)).
- **[Inference]** For this app, the first useful 1Password feature is not a tool for agents. It is reading secrets by reference (`op://...`) when your broker starts a connection.

## 3. MCP authorization, and who lets you in

### What the current spec says

The current version is **2026-07-28** ([versioning](https://modelcontextprotocol.io/specification/versioning)). It made MCP stateless and removed the `initialize` handshake ([changelog](https://modelcontextprotocol.io/specification/2026-07-28/changelog)). Many servers still use older versions, so your client must support both.

The connect flow ([authorization](https://modelcontextprotocol.io/specification/latest/basic/authorization)):

1. Call the server without a token. It answers `401` and points to its **protected resource metadata**.
2. Read that metadata to find the authorization server. Read the authorization server's own metadata.
3. Get a client ID (next table).
4. Open the browser with **PKCE** and a `resource` parameter that names the MCP server.
5. Check the `iss` value on return, swap the code for tokens, and store them against that issuer.
6. Later, a `403 insufficient_scope` means the app must ask the user for more access ("step-up").

### How a client gets its ID

The spec's order of preference ([client registration](https://modelcontextprotocol.io/specification/2026-07-28/basic/authorization/client-registration)):

| Order | Method | Meaning for a solo developer |
| - | - | - |
| 1 | **Pre-registered** | You, or the user, create an app in the vendor's console |
| 2 | **Client ID Metadata Document (CIMD)** | Your client ID is the URL of a JSON file you host. No sign-up with the vendor |
| 3 | **Dynamic Client Registration (DCR)** | The app registers itself at connect time. **Deprecated** in 2026-07-28, but still needed |
| 4 | Ask the user for a client ID | The fallback form in "Add custom" |

The spec's own CIMD example is a desktop app: `application_type: "native"`, loopback redirect addresses, and no client secret. Zed and Goose do exactly this. Each hosts one file and falls back to DCR ([Zed source](https://github.com/zed-industries/zed/blob/main/crates/context_server/src/oauth.rs), [Goose source](https://github.com/aaif-goose/goose/blob/main/crates/goose/src/oauth/mod.rs)).

You need a domain you control for that file. Vercel's consent screen shows the file's hostname as the trust signal ([Vercel](https://vercel.com/changelog/vercel-mcp-now-supports-client-id-metadata-documents)).

### Vendor by vendor

**Method.** On 31 December 2026 I sent one unauthenticated request to each public MCP address and read its public OAuth metadata. I did not register a client, sign in, or complete any flow. "Advertises" therefore means the vendor's metadata says so. It is not proof that an unknown client gets through: Figma advertises DCR and refuses unknown clients.

#### Group A: one click, nothing to register (27)

| Vendor | CIMD | DCR | Extra evidence |
| - | - | - | - |
| Notion | Yes | Yes | [Client guide](https://developers.notion.com/guides/mcp/build-mcp-client) documents both |
| Linear | Yes | Yes | [Docs](https://linear.app/docs/mcp) document DCR, and API keys |
| Vercel | Yes | Yes | CIMD clients need no review. Others need approval ([docs](https://vercel.com/docs/agent-resources/vercel-mcp)) |
| Atlassian | No | Yes | `localhost` and `127.0.0.1` are on the default allowed list ([docs](https://support.atlassian.com/security-and-access-policies/docs/available-atlassian-mcp-server-domains/)) |
| Sentry, Cloudflare, PostHog, PayPal, monday, ClickUp, Todoist, Airtable, Neon, Granola, Higgsfield, Paper (remote), Sunra | Yes | Yes | Metadata only |
| Hugging Face | Yes | Yes | Metadata does not list public clients, so use DCR |
| Stripe, Supabase, Webflow, Dropbox, Coda, Craft, Miro, GitLab | No | Yes | Metadata only |
| Intercom | No | Yes | Metadata only. A [forum post](https://community.intercom.com/apps-integrations-25/requesting-redirect-uri-allowlist-for-mcp-dcr-14501) asks for a redirect allowlist entry, so test this early |

Supabase, Coda, Miro, GitLab and Hugging Face do not list secretless clients. Expect DCR to return a client secret that you must store.

#### Group B: someone must register an app

| Vendor | Rule | Best path for a personal app |
| - | - | - |
| **Google** (Drive, Docs, Sheets, Slides, Gmail, Calendar) | No DCR or CIMD in metadata. Needs a Google Cloud project and OAuth client ([docs](https://developers.google.com/workspace/guides/configure-mcp-servers)) | Google's Personal mode (section 4) |
| **Slack** | DCR not supported. Only Marketplace and internal apps may use the MCP server. Unlisted apps cannot ([docs](https://docs.slack.dev/ai/slack-mcp-server/)) | Each user creates an internal app from your prefilled manifest link. You cannot ship one shared Slack app without Marketplace review |
| **GitHub** | Remote server does not support DCR ([docs](https://github.com/github/github-mcp-server/blob/main/docs/host-integration.md)) | Register one GitHub app yourself and use device flow, which needs no secret ([docs](https://docs.github.com/en/apps/oauth-apps/building-oauth-apps/authorizing-oauth-apps)). Or paste a personal access token |
| **Asana** | DCR not supported on V2. Self-service "MCP app" gives a client ID and secret ([docs](https://developers.asana.com/docs/integrating-with-asanas-mcp-server)) | User creates an app |
| **HubSpot, Box** | Neither method in metadata | User creates an app. I did not read their console steps |
| **Canva** | Docs say to create a Developer Portal app and turn on Canva MCP ([docs](https://www.canva.dev/docs/apps/mcp/access/)). Metadata advertises both CIMD and DCR | Follow the docs. The conflict is unresolved |

GitHub has a useful exception. Its official local server ships with a registered app built in, so on github.com it can sign in with no client ID or token. It keeps the token in memory only, so sign-in repeats after each restart ([docs](https://github.com/github/github-mcp-server/blob/main/docs/oauth-login.md)). Also note: from 5 January 2027, new GitHub apps on github.com support only expiring user tokens, so build refresh from the start.

#### Group C: closed

| Vendor | Rule | Alternative |
| - | - | - |
| **Figma** (remote) | Only clients in the Figma MCP catalog can connect. New clients join a waitlist ([docs](https://developers.figma.com/docs/figma-mcp-server/remote-server-installation/)). Staff confirm there is no self-serve registration, and OAuth with `mcp:connect` is the only supported path ([forum, May 2026](https://forum.figma.com/ask-the-community-7/support-aws-bedrock-agentcore-gateway-as-an-approved-figma-mcp-client-54046)) | The desktop server, or a stdio server on Figma's REST API |

Forum users report getting past Figma's check by sending another client's name. Do not do this: it impersonates another product and can break at any time.

An agent already on Figma's list, such as Claude Code, can connect with its own login. **[Inference]** For Figma, "let the agent connect itself" is a valid option to show, although your broker cannot control it.

## 4. Google

**Scopes.** `drive.file` is non-sensitive and covers only files opened or created with the app. Full `drive` and `drive.readonly` are restricted ([Drive scopes](https://developers.google.com/workspace/drive/api/guides/api-specific-auth)). Reading or modifying Gmail is restricted. `gmail.send` is sensitive ([Gmail scopes](https://developers.google.com/workspace/gmail/api/auth/scopes)).

**If you ship one Google app for everyone:**

- Restricted scopes need Google's review, which can take several weeks.
- If restricted data passes through a third-party server, you also need a security assessment, repeated at least every 12 months ([Google](https://developers.google.com/identity/protocols/oauth2/production-readiness/restricted-scope-verification)).
- Google's page gives no price. Third-party listings range from about $540 to $6,000 for the common tier, and those listings are old ([one comparison](https://www.switchlabs.dev/post/casa-tier-2-tier-3-security-review-providers-pricing-and-the-cheapest-option)). Treat this as a rough range only.
- Before verification you have a lifetime cap of 100 new users. In "Testing" status, access expires after seven days ([Google](https://support.google.com/cloud/answer/15549945)).

**If the user brings their own client, there is now a much better path: Personal mode.** One setup page creates the project and the OAuth client. Personal mode apps need no verification, have no user cap and no seven-day expiry, and show no "unverified app" warning. Only the Google account that created the app can authorize it. The choice cannot be changed later ([Google](https://support.google.com/cloud/answer/15549945)).

Details that matter for the wizard ([Google](https://developers.google.com/workspace/guides/configure-mcp-servers)):

- The client must have "Use this client for an AI-powered agent" selected, or calls can fail with `invalid token`. Personal mode preselects it.
- Quick setup preselects a *web* client. A desktop app may need a *Desktop* client, which Google also offers.
- One Google client covers Drive, Docs, Sheets, Slides, Gmail and Calendar. **[Inference]** So the four Google rows in the screenshot should share one setup, then ask for each product's access separately.
- An account in a Google Workspace organization may still need an admin to allow restricted scopes.

## 5. Hosted brokers

These hold OAuth apps and user tokens for you, and expose tools or a proxy.

| Broker | Published price | Self-hosting | Status in 2026 |
| - | - | - | - |
| [Composio](https://composio.dev/pricing) | Free: 10,000 tool calls a month. Standard: $18 per seat (marked "coming soon") | Enterprise only | May breach: about 0.3% of active connections leaked, including 5,001 GitHub ones ([Composio](https://composio.dev/content/composio-may-2026-security-incident)) |
| [Pipedream Connect](https://pipedream.com/docs/pricing) | Free: development only. Then $150 a month, or $99 billed yearly | Not mentioned | December attack took the service offline for days. Workflows is discontinued ([status](https://status.pipedream.com/)) |
| [Arcade](https://www.arcade.dev/pricing) | Free: 2,000 calls a month. Team: $25 plus $0.01 per call | Enterprise only | 16 December: signups paused and managed authorizations reset "as a security precaution". Resolved 19 December ([status](https://status.arcade.dev/)) |
| [Nango](https://nango.dev/pricing) | Free: 10 connections, 10,000 tool calls. Then $50 a month plus usage | Enterprise only, per [current docs](https://nango.dev/docs/guides/platform/self-hosting/self-hosting) | No incident found. It published a useful, but competitor-written, [incident summary](https://nango.dev/blog/learnings-from-the-pipedream-and-composio-security-incidents) |
| Smithery Connect | Third-party figures conflict. I could not load its price page | Not verified | Manages OAuth for MCP connections |
| [Klavis](https://www.klavis.ai/pricing) | None shown | Has a public repository | Its site now describes training environments for AI agents, so it looks like a changed focus |

**Trade-off.** A broker removes the Google, Slack and HubSpot registration work and can supply triggers. In return, a third party holds tokens to your mail, files and code, and your agents stop working when it is down.

**[Inference]** For one user the trade is poor. You register a handful of apps once, and avoid a shared target. Older advice to self-host Nango for free no longer matches its docs. If you want a broker later, add it as one more remote MCP server through "Add custom".

## 6. How other products do it

| Product | What it does | Worth copying |
| - | - | - |
| **Claude connectors** | Supports DCR, CIMD, vendor-supplied credentials held by Anthropic, credentials entered at connect time, static headers, and no auth ([docs](https://claude.com/docs/connectors/building/authentication)) | This list is the right set of authentication types. Refreshes up to five minutes before expiry |
| **ChatGPT** | CIMD, DCR or a predefined client, with PKCE. Prefers CIMD ([docs](https://developers.openai.com/apps-sdk/build/auth)) | Same order |
| **VS Code** | Configured client ID first, then a saved registration, then CIMD. Fixed loopback port 33418 ([docs](https://code.visualstudio.com/api/extension-guides/ai/mcp)) | Fixed loopback port |
| **Cursor** | Accepts a fixed client ID, secret and scopes. Asks before tool calls by default. Its docs address now redirects to a page that calls the product Grok Build ([docs](https://docs.grok.com/build/agents-window/mcp)) | Cloud agents keep separate sign-ins from the desktop app |
| **Zed** | CIMD then DCR, with tokens in the keychain. Forwards its MCP servers to external agents over ACP. Agents may also read their own config ([MCP](https://zed.dev/docs/ai/mcp), [external agents](https://zed.dev/docs/ai/external-agents)) | Closest match to this app |
| **Goose** | CIMD plus optional pre-registered client ([source](https://github.com/aaif-goose/goose/blob/main/crates/goose/src/oauth/mod.rs)) | Open-source reference in Rust |
| **Raycast** | Offers "Dynamic" OAuth, or "Static" with your own client ID ([manual](https://manual.raycast.com/ai/model-context-protocol)) | Simple wording for the custom form |
| **LibreChat** | Encrypted per-user credentials, and approve, edit or reject on tool calls ([docs](https://www.librechat.ai/docs/features/mcp)) | Edit before approve |

For the catalogue, the official [MCP Registry](https://modelcontextprotocol.io/registry/about) offers a REST API meant for marketplaces. It is still in preview and deliberately not curated. **[Inference]** Ship a small hand-checked list first, and use the registry only for search inside "Add custom".

## 7. Architecture for this app

### Pass servers directly, or run a gateway?

ACP lets the client pass MCP servers in `session/new`. Every agent must support stdio, and HTTP is optional ([ACP](https://agentclientprotocol.com/protocol/v1/session-setup)). The current Claude and Codex adapters both report HTTP support ([Claude adapter](https://github.com/agentclientprotocol/claude-agent-acp), [Codex adapter](https://github.com/agentclientprotocol/codex-acp); I read the source of both on 31 December 2026).

| | Pass servers directly | Local gateway |
| - | - | - |
| Who sees the vendor token | Every agent process | Only the gateway |
| Token refresh during a session | ACP has no way that I found to update headers | The gateway refreshes, agents notice nothing |
| Tool rules | Each agent has its own | One set for all agents |
| Audit log | Scattered | One |
| Cost | Least to build | You own a proxy |

ACP treats these values as secrets too. It says `env` and `headers` "are credentials", and that clients should keep them in operating-system secret storage.

**Choose the gateway.**

```text
Vendor MCP servers      Local stdio servers      Desktop apps (Figma, Paper)
        ^                        ^                          ^
        | vendor token           | env secret               | loopback
        +------------------------+--------------------------+
                                 |
                      Connection broker (gateway)
              vault | refresh | tool rules | approvals | log
                                 ^
                                 | http://127.0.0.1:<port>/s/<session>/<app>
                                 | + short-lived session token
              +------------------+------------------+
          Agent A (ACP)      Agent B (ACP)      Agent C (ACP)
```

Design choices, all **[Inference]** unless linked:

- **One address per app, not one merged server.** Agents already group tools by server name. Separate addresses avoid name clashes and keep Slack and Linear visibly apart. The cost is that a newly connected app appears only when a session starts or reloads.
- **Mint a token per ACP session.** It maps to agent, project and allowed tools. Revoke it when the session ends.
- **Provide a stdio bridge** for agents without HTTP support. It is a tiny command that forwards to the gateway.
- **Watch MCP-over-ACP.** A draft lets the client serve tools over the ACP connection itself, with no open port ([RFD](https://agentclientprotocol.com/rfds/mcp-over-acp)). The Claude adapter already advertises it, and the Codex adapter does so conditionally. It is a strong later replacement for the loopback address.
- **Existing gateways are a poor fit to embed.** Docker's MCP Gateway injects credentials but runs servers as containers ([docs](https://docs.docker.com/ai/mcp-catalog-and-toolkit/mcp-gateway/)). I would build on an official MCP SDK.

### Where tokens live

- **Desktop:** the OS keychain. Zed does this. If you use Electron, `safeStorage` can silently fall back to a hard-coded password on some Linux systems, so check for the `basic_text` backend and warn ([Electron](https://www.electronjs.org/docs/latest/api/safe-storage)).
- **Store per connection:** issuer, client ID and secret, access and refresh tokens, granted scopes, account label, expiry. The spec requires client credentials to be tied to the issuer that gave them.
- **One refresher only.** Notion rotates the refresh token on every use and tells clients to save it atomically and refresh one at a time ([Notion](https://developers.notion.com/guides/mcp/build-mcp-client)). Agents that each refresh the same grant would break each other.
- **Limit:** an agent with a shell runs as your user. A keychain protects secrets at rest, not against a hostile process in the same account. Strong isolation needs a sandbox or a separate OS user for agents.

### Scoping and permissions

Use three levels. The narrower one wins.

1. **Connection:** which account, which scopes, read-only if the vendor offers it. Linear has a `/mcp/readonly` address and GitHub has a `/readonly` path.
2. **Project:** which connections this project may use. Default to none, with a one-tap "use in this project".
3. **Agent:** which tools, each set to Allow, Ask or Block.

**Enforce this in the gateway, not only in the agent's permission prompt.** An agent with a shell could call the local address itself and skip its own prompt. Start with read tools on Allow and write tools on Ask. The spec says tool annotations must be treated as untrusted unless the server is trusted ([tools](https://modelcontextprotocol.io/specification/2026-07-28/server/tools)), so a server's own "read-only" label is a hint, not a control.

Agents may also load MCP servers from their own config files. Your rules do not cover those. Detect them where you can and show "Configured in Claude Code, not managed here".

### Agents on a remote server

| Option | Tokens | Works with laptop closed | Use for |
| - | - | - | - |
| **A. Tunnel back** to the laptop's gateway | Stay on the laptop | No | Interactive work, desktop apps |
| **B. Separate sign-in per server**, with a gateway on that server | A separate grant on the server | Yes | Scheduled agents, channels |
| C. Copy tokens to the server | Same grant in two places | Yes | Avoid: refresh rotation conflicts, and one leak affects both |

Start with A, add B when you need always-on agents. Notes for B:

- The browser is on your laptop, so the laptop catches the redirect and passes the code to the server's gateway to finish.
- A headless Linux server usually has no keychain. Use a key-encrypted file readable only by the gateway's own OS user. Anyone with root on that server can still read it, and the UI should say so.
- The gateway now makes requests from inside your network. The MCP guidance requires protection against server-side request forgery for clients deployed to a server ([security guide](https://modelcontextprotocol.io/docs/2026-07-28/tutorials/security/security_best_practices)).
- Telegram allows polling or webhooks, not both, and marks updates as handled when read. Give each bot exactly one host.

### Risks and controls

| Risk | What happens | Control |
| - | - | - |
| **Tool poisoning** | A server hides instructions in a tool description that the model reads and you do not ([Invariant Labs](https://invariantlabs.ai/blog/mcp-security-notification-tool-poisoning-attacks)) | Show full descriptions. Prefer vendor-run servers |
| **Rug pull** | Descriptions change after approval (same source) | Store a hash of each tool. On change, pause it and show the difference |
| **Stdio servers** | They run any code with your privileges | The spec requires showing the exact, untruncated command, a clear warning, and explicit approval. Pin versions, and sandbox if possible |
| **Token passthrough** | A server forwards a token that was not issued for it. The spec forbids this | Never forward the agent's session token upstream, and never give the agent the vendor token |
| **Malicious sign-in address** | A real case: `mcp-remote` ran OS commands from a crafted address, CVSS 9.6 ([CVE-2025-6514](https://nvd.nist.gov/vuln/detail/CVE-2025-6514)) | Allow only `https`, plus loopback `http`. Never open addresses through a shell |
| **Open local port** | Web pages or other programs call the gateway | Require the token, check `Origin` and `Host`, bind to loopback only |
| **Data moving between apps** | A message in Slack tells the agent to send your Drive files elsewhere | Ask on every write. Keep connections per project. Limit agents started from a channel |

## 8. Recommendation

### Build order

1. **Broker and vault**, with a session token and address per agent.
2. **Remote MCP + OAuth**: CIMD, then DCR, then a manual client ID. Host the metadata file. Start with Linear, Notion, Sentry, Vercel, Atlassian and Cloudflare.
3. **API key** and **Add custom** (remote address or local command).
4. **Guided own-app setup**: Google first (Personal mode), then GitHub (device flow), then Slack tools.
5. **Local desktop apps**: Paper, Figma desktop.
6. **Channels** as a separate "Messaging" section: Telegram first, because it needs only a token and polling. Then Discord, then Slack.
7. **Skip for now**: WhatsApp, native OAuth integrations, hosted brokers.

### Can each screenshot row be one click?

| App | Today | How |
| - | - | - |
| Coda, Craft, Higgsfield, Sunra, Paper Cloud | Likely yes (metadata only, untested) | Remote MCP + OAuth |
| Paper | Yes, if Paper Desktop is installed | Local stdio |
| Google Drive, Docs, Sheets, Slides | No. One setup shared by all four | Own Google client in Personal mode |
| Canva | No, per its docs | Own Developer Portal app |
| Figma | No | Desktop server, or the agent's own login |
| Slack | No | Own internal app from a manifest link |
| Discord, Telegram | No, but short | Bot token, then pairing |
| WhatsApp | No | Do not offer yet |
| 1Password, Bitwarden | Different feature | Credential provider |

### One catalogue entry, many flows

Each app row should declare how it connects, so one screen can serve every app:

```json
{
  "id": "linear",
  "kind": "tools",
  "methods": [
    { "type": "remote_mcp_oauth", "url": "https://mcp.linear.app/mcp", "client": ["cimd", "dcr"] },
    { "type": "remote_mcp_key", "url": "https://mcp.linear.app/mcp", "header": "Authorization" }
  ],
  "runsOn": ["this_device", "server"]
}
```

### Connect flows that need mockups

1. **One-click sign-in**: what the agent can do → "Waiting for your browser" with cancel and copy link → account and tools confirmed.
2. **Guided own-app setup**: numbered steps, deep link, copyable redirect address, client ID and secret fields, a test step. Variants: Google Personal mode, Slack manifest.
3. **API key**: field, "where do I find this?" link, test.
4. **Device code**: short code, open link, waiting (GitHub).
5. **Local desktop app**: detecting → found, or not installed, or not running, with retry.
6. **Local command approval**: full command, environment variable names, warning, approve.
7. **Channel setup**: bot token → test message → pair your account → choose agent, project and allowed senders.
8. **Credential provider**: unlock or link, choose which vault or items agents may use.
9. **Add custom**: paste an address or command → the app checks it → goes to flow 1, 2, 3 or 6. Include registry search.
10. **Choose where it runs**: this device or a named server, with a separate sign-in per server.
11. **Ask for more access**: the agent needs a new scope during a task.
12. **Tool approval during a task**: app, account, tool, arguments, then allow once, always, or deny.
13. **Tools changed**: before and after, keep or block.
14. **Disconnect**: what stops working, delete local tokens, link to revoke at the vendor.
15. **Not available**: why (Figma, WhatsApp) and the alternatives.

A **connection detail page** ties these together: account, where it runs, granted access, tool list with Allow, Ask and Block, projects that use it, recent calls, reconnect, disconnect.

### Connection states that need mockups

| State | Row shows | Action |
| - | - | - |
| Not connected | Connect | Connect |
| Needs setup | "Needs your own app" | Set up |
| Waiting for browser | Spinner, cancel, copy link | Cancel |
| Waiting for admin approval | Notice (Slack, Atlassian, Google Workspace) | Check again |
| Connecting | Reading tools | None |
| Connected | Account name, green mark | Manage |
| Connected, limited | "Read only", or partial access | Add access |
| Connected, more than one account | Count | Manage |
| Not used in this project | "Off here" | Turn on |
| Sign-in expired or revoked | Warning | Reconnect |
| Tools changed | Review badge | Review |
| Desktop app not running | "Open Figma" | Open, retry |
| Server offline | Server name and last seen | Retry |
| Vendor error or rate limit | Short cause and time | Retry, details |
| Managed by the agent | "Configured in Claude Code" | View |
| Not available | Reason | Alternatives |

Channels add three: **Listening**, **Pairing pending**, **Paused**.

## 9. What I could not verify

- **No sign-in was tested.** Group A rests on metadata, plus vendor docs where linked. Test each one with a real client before marking it "one click". Watch for exact-port matching on loopback redirects.
- **Canva:** docs require a Developer Portal app, while metadata advertises CIMD and DCR. I do not know which wins for an unknown client.
- **HubSpot and Box:** I read only metadata, not their setup docs.
- **WhatsApp personal agents:** the "no longer supported" text comes from a secondary source.
- **Security assessment prices:** third-party and dated.
- **Smithery:** pricing and self-hosting.
- **Klavis:** the change of focus is read from its site, with no announcement found.
- **Agent behaviour while a gateway waits for approval:** agents may time out a slow tool call. Test this with each agent.
- **Raycast and Goose:** I did not confirm where Raycast stores MCP tokens, or trace Goose's storage fully.
- **Google Personal mode with a desktop loopback redirect:** Google documents both parts, but I did not find them documented together.

## 10. Read these first

1. [MCP client registration](https://modelcontextprotocol.io/specification/2026-07-28/basic/authorization/client-registration): the rules that decide whether "one click" is possible.
2. [MCP security best practices](https://modelcontextprotocol.io/docs/2026-07-28/tutorials/security/security_best_practices): read "Local MCP Server Compromise" and "Token Passthrough" before designing the approval screens.
3. [Zed's `oauth.rs`](https://github.com/zed-industries/zed/blob/main/crates/context_server/src/oauth.rs): a working desktop client with CIMD, DCR fallback and keychain storage.
