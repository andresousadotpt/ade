# Registries for the marketplace tab: what exists, and what to build

Checked on 31 December 2026 with light, unauthenticated requests. Each fact is marked by how it was established:

- **[tested]**: seen in a live response during this research.
- **[docs]**: stated in the provider's own documentation or terms.
- **[secondary]**: reported by a third party, not checked here.
- **[inference]**: my conclusion from the evidence.

## 1. Short answer

**No registry holds everything.** The closest thing to a shared upstream is the official MCP Registry. It is open and its data is public domain, but it has no categories, no popularity figures and no reliable auth information, and it is lightly moderated. It covers MCP servers only, not apps that connect in other ways.

**Do not build a universal aggregator.** Build a small curated catalogue: 50 to 150 hand-picked apps in a repo, enriched by a scheduled script and published as one static JSON file. Cover the long tail with "Add custom", which takes a URL and works out the auth type by itself.

Three findings drive that advice:

1. **The aggregator layer is unstable and closing up.** Smithery's API shut down on 31 October 2026. PulseMCP retired its old API. Glama now needs a key and forbids bulk redistribution. Docker's catalogue repo is archived.
2. **Vendors have started describing themselves.** 10 of the 21 vendor domains I checked serve `/.well-known/ai-catalog.json`, and some link to an MCP Server Card. That makes third-party directories less necessary over time [inference].
3. **Listing an app is the easy part; connecting is harder.** Figma, Slack, GitHub and Google do not let an unknown client connect with one click (section 5.5). No registry's data shows this.

## 2. The official MCP Registry

Base URL: `https://registry.modelcontextprotocol.io`

### Status and API

- Still labelled **preview**: "Breaking changes or data resets may occur" and there are no uptime or durability guarantees [docs: [about](https://github.com/modelcontextprotocol/registry/blob/main/docs/modelcontextprotocol-io/about.mdx), [aggregators](https://github.com/modelcontextprotocol/registry/blob/main/docs/modelcontextprotocol-io/registry-aggregators.mdx)].
- The v0.1 API has been frozen since 24 October 2025 [docs: [README](https://github.com/modelcontextprotocol/registry)]. The live build was 1.8.63, from 30 December 2026 [tested: `/v0.1/version`].
- Reads need no key [tested].

| Need | Request |
|---|---|
| List | `GET /v0.1/servers?limit=100&version=latest` (100 is the maximum; 1000 returns 422) |
| Next page | `&cursor=<metadata.nextCursor>`, for example `com.example/my-server:1.0.0` |
| Search | `&search=notion` |
| Changes only | `&updated_since=2026-12-31T00:00:00Z` |
| One server | `GET /v0.1/servers/com.notion%2Fmcp/versions/latest` (encode the slash) |

For incremental sync, keep the same timestamp while following every cursor, save the checkpoint only after all pages succeed, overlap windows slightly, and dedupe by name and version. Results include deleted servers, so apply those too [docs: aggregators guide].

### Schema (`server.json`, 2025-12-11)

Required: `name`, `description` (100 characters maximum), `version`.
Optional: `title`, `websiteUrl`, `repository`, `icons`, `packages`, `remotes`, `_meta` [tested: [schema](https://static.modelcontextprotocol.io/schemas/2025-12-11/server.schema.json)].

`name` is reverse-DNS, such as `com.notion/mcp`. The publisher must prove control of the domain or GitHub account.

### Size

The API returns no total. I did not crawl it.

- 104,119 servers and 391,059 version rows on 24 December 2026, growing by about 1,073 servers a day [secondary: [Tech Bytes, reporting a Scalix census](https://techbytes.app/posts/census-of-all-104119-servers-in-the-official-mcp-registry/)].
- 86,956 servers on 9 December 2026 [secondary: [Stingrai](https://www.stingrai.io/blog/mcp-server-registry-census-2026)].
- The top 10 namespaces published 15% of all entries, many of them auto-generated wrappers [secondary: Tech Bytes].

### Data quality

From five pages of 100 (four at chosen alphabetical positions, one of entries updated that day). This is not a random sample [tested]:

- **Icons** were present on 3% to 75% of entries, depending on the page.
- **Titles** were present on 76% to 99%.
- **Auth** is mostly undeclared. The census found 82% of remote servers declare no header, which does not mean they are open [secondary].
- **Search is noisy.** `search=notion` returned 25 entries, one of them Notion's. `search=github` filled a full page of 100.
- **Titles can mislead.** `com.foreverworks/notion` has the title "Notion" and an icon, but Notion did not publish it. Namespace proof shows who published an entry, not whose product it is.
- **Coverage has gaps.** I found vendor entries for Notion, Linear, Figma, GitHub, Stripe, Sentry, Atlassian, Canva, Supabase, Neon, Airtable, Webflow, PostHog, Todoist, Hugging Face and Exa. I found none under an obvious vendor name for Slack, Asana, HubSpot, Intercom, Granola or Miro.

### What it lacks

Categories, popularity, ratings, verified-brand status, security scanning, reliable auth type, reliable icons, and whether a new client is allowed to connect. The registry calls its data "deliberately unopinionated" and leaves curation to downstream aggregators [docs: about].

### Stance on aggregators, and terms

- Aggregators are the intended consumer. Pull "on a regular but infrequent basis (e.g., once per hour)" and keep your own copy [docs].
- Host apps are **not** meant to call it directly [docs: about]. So the ADE should read your index, not query the registry on each keystroke.
- A "subregistry" serves the same OpenAPI shape and adds its own fields under `_meta` [docs].
- Moderation is minimal. Low-quality, buggy and vulnerable servers are not removed [docs: [moderation policy](https://github.com/modelcontextprotocol/registry/blob/main/docs/modelcontextprotocol-io/moderation-policy.mdx)].
- **Metadata is dedicated to the public domain under CC0 1.0**, so you can copy and republish it. Do not imply affiliation with the "Official MCP Registry" [docs: [terms](https://github.com/modelcontextprotocol/registry/blob/main/docs/modelcontextprotocol-io/terms-of-service.mdx)]. CC0 covers the metadata, not the logos an icon URL points to [inference].

## 3. Other sources

| Source | Open API? | Size | Useful fields | Reuse terms | Use it? |
|---|---|---|---|---|---|
| **Official MCP Registry** | Yes, no key | ~104k [secondary] | name, remotes, packages, some icons | CC0 | **Yes, main source** |
| **Vendor AI Catalog / Server Card** | Yes, no key | 10 of 21 domains checked | title, description, icon, remote URL | None stated | **Yes, for picked apps** |
| **[ToolHive catalogue](https://github.com/stacklok/toolhive-catalog)** | JSON in GitHub | 108 servers, 300 skills | tier, tags, tools, SVG icon | Apache-2.0 | **Yes, for tags and tier** |
| **[Docker MCP Catalog](https://desktop.docker.com/mcp/catalog/v3/catalog.yaml)** | YAML file, no key | 313 | category, tags, icon, oauth, secrets, pulls | Repo MIT, **now archived** | Seed only |
| **[Claude plugins repo](https://github.com/anthropics/claude-plugins-official)** | JSON in GitHub | 316 | category, description, homepage | Apache-2.0 | Seed for categories |
| **[Cline marketplace](https://api.cline.bot/v1/mcp/marketplace)** | JSON, no key | 199 | category, logo, stars, downloads | Repo MIT; API data not stated | Reference only |
| **[GitHub MCP Registry](https://github.com/mcp)** | `api.mcp.github.com/v0.1/servers`, no key | 1,453 | stars, topics, licence, avatar | No data licence found | Optional, for stars |
| **[PulseMCP](https://www.pulsemcp.com/api)** | Free JSON catalogue and MCP server, no key | 64 parts; perhaps 20k+ entries [inference] | own descriptions, per-remote auth | API use allowed; claims the compilation; redistribution not addressed | Look things up; ask before republishing |
| **[Glama](https://glama.ai/policies/terms-of-service)** | Key required (401) | 157,905 | tools, scores, usage | Credit on every page and a link per record; **no bulk redistribution or feeds** | No |
| **[Smithery](https://www.smithery.ai/)** | **API shut down 31 Oct 2026** | Not found | Website only | Not found | No |
| **[mcp.so](https://mcp.so/)** | None found | Not found | Categories on the site | No data licence in terms | No |
| **[Composio](https://docs.composio.dev/toolkits.md)** | API needs a key; docs table is public | 2,624 toolkits | auth type, tool count | Terms restrict data mining and robots | A product to consider, not a data source |
| **[Claude directory](https://claude.com/docs/connectors/directory)** | No documented public API | Site shows 2,639 | verified/community label, categories | Terms cover submitters, not reuse | Reference only |
| **[Cursor plugins](https://github.com/cursor/plugins)** | JSON in GitHub | 648 | description | No licence detected | Reference only |
| **[OpenAI plugins](https://github.com/openai/plugins)** | JSON in GitHub | 65 | category | Licence not checked | Reference only |
| **[awesome-mcp-servers](https://github.com/punkpeye/awesome-mcp-servers)** | Markdown | Not counted | category, link | MIT | No, needs parsing |

Counts and access results are [tested] unless marked. Notes:

- **Smithery** is now part of Arcade. Its notice says the API, accounts, keys, CLI and SDKs stop working, and the site stays as a directory [docs: smithery.ai].
- **PulseMCP** returned 410 for `v0beta` and 401 for `v0.1`. Its new free catalogue is at [`/catalog/global.json`](https://www.pulsemcp.com/catalog/global.json). Verified status and visitor estimates are a $20/month tier, described as "coming very soon". Its terms ban scraping but allow the API and MCP server ([terms](https://www.pulsemcp.com/terms-of-service)).
- **Docker**: the repo is archived and its last commits are from November 2026. The YAML file was still regenerated on 31 December, so I would not depend on it lasting [inference].
- **Claude directory**: an undocumented endpoint, `api.anthropic.com/mcp-registry/v0/servers`, returned an empty list for the parameters I tried. Do not build on it.
- **VS Code**: I did not confirm how its gallery is fed.

### New: AI Catalog and MCP Server Cards

- **[AI Catalog](https://ai-catalog.io)** is a JSON list of a domain's MCP servers, agents and skills, served at `/.well-known/ai-catalog.json`. It is a v0.9 release candidate under the Linux Foundation [docs].
- **[MCP Server Card](https://modelcontextprotocol.io/seps/2127-mcp-server-cards.md)** describes one remote server: name, title, icon, URL. SEP-2127 is Final, but the wire format is kept in a repo still named "experimental" [docs].

Vendors serving a catalogue: Notion, GitHub, Vercel, Cloudflare, Hugging Face, Supabase, Neon, PostHog, Exa, Resend.
Not found: Linear, Figma, Stripe, Sentry, Atlassian, Canva, Slack, Airtable, Todoist, PayPal, Anthropic [tested].

## 4. Overlap and dedupe

### The same four apps across sources [tested]

| App | Official registry | GitHub registry | Docker | PulseMCP |
|---|---|---|---|---|
| **Notion** | `com.notion/mcp`; `/mcp` and `/sse`; no icon, title or repo | `makenotion/notion-mcp-server`; old `/sse` URL only | Two entries: `notion` (container, token) and `notion-remote` (OAuth) | `notion`; repo, npm package and remote in one record |
| **Linear** | `app.linear/linear`; `/mcp` and `/mcp/readonly`; icon | Not found under the official name | `linear` (remote) | `linear`; repo given as `linear/changelog`, not a server repo |
| **GitHub** | `io.github.github/github-mcp-server`; remote and container | Same name | `github-official`, plus the archived `github` | `github` |
| **Figma** | `com.figma.mcp/mcp`; no icon | Same name | No entry starting `figma` | `figma`; described as the desktop app, but with the remote URL |

### Which key to use

| Key | Verdict |
|---|---|
| **Canonical remote URL** | **Best join for remote servers.** `https://mcp.notion.com/mcp` appeared in the registry, Server Card, Docker, ToolHive and PulseMCP |
| **Registry name** | **Best stored ID** where one exists. Notion's and GitHub's Server Cards use the same name as the registry. Repackagers use their own, such as `io.github.stacklok/notion-remote` |
| **Package name** | Good for local servers. Remove the version and keep the registry type: `npm:@notionhq/notion-mcp-server` |
| **Repo URL** | Weak. One repo can hold many servers, remote servers often have none, and some are wrong |
| **Display name** | Never. PulseMCP lists many different servers called "Notion" |

To normalise a remote URL: lowercase the host, drop default ports, the trailing slash and the fragment. **Keep the path and query**, because `/mcp/readonly` or `?tools=` can be a different server. Treat `/sse` and `/mcp` on one host as the same server only when one record lists both.

**One app can have several connections.** Notion has a remote OAuth server and a local token server. Model the app as the card the user sees, with a list of connections beneath it. Most registries mix the two, which causes much of the duplication [inference].

## 5. If you build it: a realistic design

### 5.1 Pipeline

```
apps/*.yaml (your picks)
   + official registry, by name
   + vendor Server Card, if any
   + auth probe
        -> validate -> catalog.json + icons/ -> CDN -> ADE (keeps last good copy)
```

The [ACP registry](https://github.com/agentclientprotocol/registry) is a good model [tested]:

- One folder per entry, with `agent.json` and a required `icon.svg`.
- CI validates against a JSON Schema and checks each agent's auth handshake.
- An hourly job (`17 * * * *`) updates versions and commits to `main`.
- It uploads an immutable versioned snapshot and a `latest/` copy cached for 5 minutes, to Cloudflare R2.
- The whole index is one 78 KB file for 46 agents.

It can also **fill your Agents tab directly**: [registry.json](https://cdn.agentclientprotocol.com/registry/v1/latest/registry.json) needs no key and the repo is Apache-2.0.

### 5.2 Sources and schedule

| Job | Frequency |
|---|---|
| Fetch each picked app by name from the official registry | Daily |
| Fetch its Server Card, if any | Daily |
| Probe auth on each remote URL | Weekly, and when the URL changes |
| Full registry sync | Not needed |

Never publish an empty or much smaller file because a source failed. Keep the previous values and fail the job.

### 5.3 Curation overlay

One small file per app. Your values always win over fetched ones.

```yaml
id: notion
name: Notion
tagline: Search and edit pages and databases   # under 40 characters
category: documents
connections:
  - registry: com.notion/mcp
    recommended: true
```

Write taglines by hand. The registry allows 100 characters, which is too long for the cards in the reference design. Use your own six to eight categories, because sources disagree: Docker's file has 42, including both `ai` and `ai-ml`.

### 5.4 Trust signals

Show facts, not scores:

1. **Vendor-run**: the registry namespace, the remote host and the vendor's domain match (`com.notion` and `mcp.notion.com`). This is strong but needs exceptions: GitHub uses `api.githubcopilot.com`.
2. **Self-published**: the vendor's own domain serves the catalogue or card.
3. **Reviewed by you**: a date in the overlay.
4. **Community**: everything else, labelled clearly.

None of these is a security audit. For local packages, pin the version and show the exact command before running it.

### 5.5 Auth probe

The current MCP specification requires servers that use its authorization to publish OAuth Protected Resource Metadata (RFC 9728). Client ID Metadata Documents (CIMD) are preferred, and Dynamic Client Registration (DCR) is deprecated but still allowed [docs: [authorization](https://modelcontextprotocol.io/specification/2026-07-28/basic/authorization.md)].

1. Send `initialize` with no token.
2. Read `resource_metadata` from the `WWW-Authenticate` header, or try `/.well-known/oauth-protected-resource<path>`.
3. Fetch the authorization server's metadata. Record `registration_endpoint` (DCR) and `client_id_metadata_document_supported` (CIMD).

I ran this on 50 URLs [tested]:

| Result | Count | Meaning |
|---|---|---|
| 401 with metadata | 36 | OAuth. 30 advertise DCR, 1 CIMD only (PagerDuty), 5 neither |
| 401 without metadata | 1 | Old Atlassian `/v1/mcp`; the newer `/v2/mcp` is fine |
| 200 | 11 | No auth, **or** optional or delayed auth |
| Unreachable | 2 | URLs I guessed |

**Two traps:**

- **A 200 does not mean "no auth".** Gmail, Drive and Calendar answer `initialize` without a token but publish OAuth metadata. If there is a 200 *and* metadata, set the type by hand.
- **DCR support does not mean you may connect.** Figma advertises it, but its docs limit access to clients in its catalogue.

**Apps where Connect needs work from you first:**

| App | What is needed |
|---|---|
| Figma | Only clients in its catalogue can connect; others [join a waitlist](https://developers.figma.com/docs/figma-mcp-server/remote-server-installation/) |
| Slack | A registered Slack app; only [Marketplace or internal apps](https://docs.slack.dev/ai/slack-mcp-server/) are allowed |
| GitHub | Your own [GitHub App or OAuth App](https://github.com/github/github-mcp-server/blob/main/docs/host-integration.md), or a personal access token |
| Google Workspace | Your own Google Cloud project and [OAuth client](https://developers.google.com/workspace/guides/configure-mcp-servers) |
| Asana, HubSpot, Box | Neither DCR nor CIMD advertised, so probably a pre-registered client [inference] |

Record this as `clientSetup` in the schema so the UI can say "Needs setup" instead of failing after a click.

### 5.6 Icons

Order: your own file, Server Card icon, registry icon, then a letter tile. Copy icons to your CDN so the app does not contact dozens of hosts, and sanitise SVGs. [Simple Icons](https://github.com/simple-icons/simple-icons) is CC0 as a project, but [individual logos may not be](https://github.com/simple-icons/simple-icons/blob/develop/DISCLAIMER.md), and it had no Slack icon at the slug I tried. Logos remain trademarks: use them only to identify the service.

### 5.7 Search and hosting

- **Search**: filter in memory on name, tagline, category and aliases. A few hundred entries need no search service. Cline's 199 entries are 155 KB of JSON.
- **Hosting**: GitHub Actions plus any static host. Bundle a copy in the app so the tab works offline.

### 5.8 Smallest useful version

1. 30 to 50 overlay files, starting from the mockup list in section 8.
2. One script: fetch, probe, validate, write `catalog.json`.
3. A marketplace tab that reads the file, with in-memory search.
4. "Add custom": paste a URL, probe it, show the auth type, connect.

Add the daily job only once the list is stable; until then, run the script by hand.

### 5.9 Not worth doing

- Mirroring the ~104k-entry registry, or deduping across every directory.
- Scraping Glama, mcp.so, Smithery or the Claude directory.
- Popularity rankings, ratings, reviews or your own security scanning.
- Automatic categorisation by a model, at this size.
- Serving the full subregistry API. Do it only if another MCP client needs to read your catalogue.

## 6. Skills registries

| Source | Access | Notes |
|---|---|---|
| **[Agent Skills spec](https://agentskills.io/specification.md)** | Open standard | Defines the `SKILL.md` folder format. It is a specification, not a registry |
| **[skills.sh](https://skills.sh)** (Vercel) | [Documented API](https://skills.sh/docs/api) needs a Vercel OIDC token. `/api/search` answered without one but is not in the docs I read | Shows 1,872,681 all-time skills. Ranked by install telemetry. Has an "official" section and security audits |
| **[anthropics/skills](https://github.com/anthropics/skills)**, **[openai/skills](https://github.com/openai/skills)** | GitHub | First-party. GitHub detects no single licence, so check each skill |
| **[ToolHive skills](https://github.com/stacklok/toolhive-catalog)** | GitHub | 300 entries, Apache-2.0 |
| **[Skills discovery RFC](https://github.com/cloudflare/agent-skills-discovery-rfc)** | Draft 0.2.0 | Vendors publish at `/.well-known/agent-skills/` with a SHA-256 digest |

**Advice:** use the same pattern. Curate 20 to 40 skills by repo, path and commit, and let users add any GitHub repo. A skill has no "Connect" step, only "Install". It can carry scripts and instructions the agent will follow, so pin the commit and show the contents before installing.

## 7. Recommendation

**Build a curated catalogue, not an aggregator.** Use the official registry as the upstream, vendor Server Cards where they exist, and your own overlay for names, taglines, categories and icons.

- **Why not use one directory?** The open one is uncurated. The curated ones are closed, restrictive or were recently shut down.
- **Why not aggregate everything?** The reference design shows a few hundred recognisable apps. Filtering 104k entries to find them costs more than listing them [inference].
- **What would change this?** Offering the ADE to other people, or wanting search over the long tail. Then add a daily `updated_since` sync into a separate "Community" index, clearly labelled.
- **Consider Composio** if owning OAuth apps for Slack, Google and GitHub becomes the bottleneck. Its docs list managed OAuth apps for Slack, GitHub, Notion, Linear and Figma. The cost is a third party in the path of your tokens and data. I did not check pricing.

### Proposed entry, filled in for Notion

Values come from live responses, except those marked as yours.

```json
{
  "id": "notion",
  "kind": "app",
  "name": "Notion",
  "tagline": "Search and edit pages and databases",
  "category": "documents",
  "tags": ["notes", "wiki", "databases"],
  "publisher": { "name": "Notion", "domain": "notion.com" },
  "links": { "website": "https://developers.notion.com/docs/mcp" },
  "icon": {
    "path": "icons/notion.svg",
    "source": "https://mcp.notion.com/notion-logo-block-sticker.svg"
  },
  "trust": {
    "level": "vendor",
    "evidence": ["registry-namespace", "vendor-ai-catalog", "server-card"],
    "reviewedAt": null
  },
  "connections": [
    {
      "id": "remote",
      "recommended": true,
      "type": "mcp-remote",
      "transport": "streamable-http",
      "url": "https://mcp.notion.com/mcp",
      "auth": {
        "type": "oauth",
        "registration": ["cimd", "dcr"],
        "clientSetup": "none",
        "resourceMetadata": "https://mcp.notion.com/.well-known/oauth-protected-resource/mcp",
        "authorizationServers": ["https://mcp.notion.com"],
        "source": "probe",
        "checkedAt": "2026-12-31"
      }
    },
    {
      "id": "local",
      "recommended": false,
      "type": "mcp-package",
      "transport": "stdio",
      "package": { "registry": "npm", "name": "@notionhq/notion-mcp-server", "version": null },
      "auth": { "type": "api_key", "clientSetup": "user-token", "source": "docker-catalog" }
    }
  ],
  "keys": {
    "registryName": "com.notion/mcp",
    "remoteUrls": ["https://mcp.notion.com/mcp", "https://mcp.notion.com/sse"],
    "packages": ["npm:@notionhq/notion-mcp-server"],
    "repo": "https://github.com/makenotion/notion-mcp-server"
  },
  "status": "active",
  "sources": [
    { "name": "mcp-registry", "version": "1.2.0", "updatedAt": "2026-11-30T19:36:23Z" },
    { "name": "server-card", "url": "https://mcp.notion.com/mcp/server-card" }
  ]
}
```

- **Yours, from the overlay:** `id`, `tagline`, `category`, `tags`, `trust.level`, `recommended`.
- **`version: null`** must become a pinned version before the package is run. I did not record one.
- **`auth.type`:** `none`, `oauth`, `oauth_optional`, `api_key`.
- **`auth.clientSetup`:** `none`, `user-token`, `own-oauth-app`, `vendor-approval`.
- **`status`:** `active`, `deprecated`, `deleted`, matching the registry.
- `clientSetup: "none"` for Notion is based on advertised CIMD and DCR. I did not complete a login.

## 8. Mockup data

Taglines are mine, all under 40 characters. Auth comes from the probe and vendor docs; no login was completed. **OAuth\*** means setup or approval is needed first.

| Category | App | Tagline | Auth |
|---|---|---|---|
| Productivity | Linear | Issues, projects and cycles | OAuth |
| Productivity | Slack | Search and send messages | OAuth\* |
| Productivity | Todoist | Tasks, projects and reminders | OAuth |
| Productivity | Asana | Tasks and project tracking | OAuth\* |
| Productivity | Google Calendar | Events and availability | OAuth\* |
| Documents | Notion | Search and edit pages and databases | OAuth |
| Documents | Google Drive | Search, read and add files | OAuth\* |
| Documents | Airtable | Bases, tables and records | OAuth |
| Documents | Atlassian | Jira issues and Confluence pages | OAuth |
| Documents | Dropbox | Find and manage files | OAuth |
| Design | Figma | Design context for code | OAuth\* |
| Design | Canva | Designs, assets and exports | OAuth |
| Design | Miro | Boards and diagrams | OAuth |
| Design | Webflow | Sites, pages and CMS content | OAuth |
| Design | Excalidraw | Hand-drawn diagrams | None |
| Development | GitHub | Repos, issues and pull requests | OAuth\* or token |
| Development | Vercel | Projects, deployments and logs | OAuth |
| Development | Supabase | Postgres, auth and storage | OAuth |
| Development | Sentry | Errors, traces and issues | OAuth |
| Development | Cloudflare | Workers, DNS and storage | OAuth |
| Research | Exa | Web search built for agents | Optional OAuth |
| Research | Context7 | Current docs for code libraries | Optional OAuth |
| Research | DeepWiki | Ask questions about GitHub repos | None |
| Research | Hugging Face | Models, datasets and papers | Optional OAuth |
| Research | Microsoft Learn | Official Microsoft docs | None |

## 9. What I could not verify

- **Registry size.** Both figures are third-party. I did not crawl to confirm them.
- **Real connections.** I stopped before login. A server that advertises DCR may still refuse a new client, as Figma's docs show.
- **Optional auth.** For Exa and Hugging Face I saw a 200 plus OAuth metadata. I did not test which tools work without login.
- **Glama's records**, because the API needs an account.
- **PulseMCP's total and redistribution rights.** I read 2 of 64 parts, and the terms do not address republishing.
- **Reuse terms** for the GitHub registry, the Cline API and the Cursor plugin list: I found no explicit data licence, but did not search exhaustively. I did not check the OpenAI plugin list.
- **mcp.so and Smithery sizes**, and whether mcp.so has an undocumented API.
- **1Password, Bitwarden, Telegram, WhatsApp and Discord**, which appear in the reference design. I did not check whether they have official MCP servers.
