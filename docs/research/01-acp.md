# ACP and the agent registry: findings for the ADE

Snapshot date: 2026-12-31. Everything here moves fast: the registry is updated hourly and the protocol repo gets releases about every week.

How to read this report:

- Statements with a source link come from that source.
- **[Inference]** marks my own conclusion.
- Section 9 lists what I could not verify.
- No agent was installed or run. I read files, docs and source code, and sent HEAD requests to the binary archives.

Source snapshots:

| Repo | Commit |
| --- | --- |
| [registry](https://github.com/agentclientprotocol/registry) | `c955149b` (2026-12-31) |
| [agent-client-protocol](https://github.com/agentclientprotocol/agent-client-protocol) | `be49d122` (2026-12-31) |
| [zed](https://github.com/zed-industries/zed) | `a83ce671` (2026-12-29) |
| [typescript-sdk](https://github.com/agentclientprotocol/typescript-sdk) | `cacc0a65` (v2.16.1) |
| [rust-sdk](https://github.com/agentclientprotocol/rust-sdk) | `63567678` |
| [goose](https://github.com/block/goose) | `250d77de` (2026-12-24) |

## 0. What matters most

1. The registry index is one public JSON file, currently with 46 entries (45 distinct agents plus one legacy alias).
2. The registry says how to launch an agent. It does not say how the agent authenticates, whether it takes HTTP MCP servers, or what it supports. The client learns that only by launching the agent and calling `initialize`.
3. ACP v1 is the stable version. ACP v2 is in Preview, and 3 of 43 probed agents answer it. Build on v1 and keep a version boundary in the code.
4. MCP servers go to the agent in `session/new`. Every agent must accept stdio servers. HTTP servers are optional, and they do carry auth headers. So one integrations tab can feed all agents, with a fallback for agents that lack HTTP.
5. There is no standard remote transport yet. The proposal is a Draft. SDKs ship it as an extra or experimental module.

## 1. Registry

### Index URLs

| URL | Contents |
| --- | --- |
| `https://cdn.agentclientprotocol.com/registry/v1/latest/registry.json` | Default index. 46 entries. The one to use. |
| `.../registry-for-jetbrains.json` | Answered with a 302 to `resources.jetbrains.com/agentclientprotocol/registry-ai-assistant.json`. |
| `.../registry-for-jetbrains-preview.json` | Same agents, with preview versions where they exist (Claude Agent, Codex and Junie today). Preview builds are not verified. |
| `.../registry-for-jetbrains-air.json` | Excludes Gemini CLI. |
| `.../<agent-id>.svg` | Icon for each agent. |

Sources: [README](https://github.com/agentclientprotocol/registry/blob/main/README.md), [FORMAT.md](https://github.com/agentclientprotocol/registry/blob/main/FORMAT.md), direct fetches.

The default index is 78 KB, is served with `cache-control: public, max-age=300`, an `etag`, and `access-control-allow-origin: *`. A web view can fetch it directly.

### Schema

Schemas: [agent.schema.json](https://github.com/agentclientprotocol/registry/blob/main/agent.schema.json), [registry.schema.json](https://github.com/agentclientprotocol/registry/blob/main/registry.schema.json).

```
{ version: "1.0.0", agents: Agent[], extensions: [] }

Agent {
  id            required   ^[a-z][a-z0-9-]*$
  name          required
  version       required   X.Y.Z
  description   required
  license_url   required   (one hardcoded exemption: dimcode)
  distribution  required   one or more of binary | npx | uvx
  repository, website, authors[], license, icon   optional
}
binary: { "<platform>": { archive*, cmd*, sha256?, args?, env? } }
npx / uvx: { package*, args?, env? }
```

Notes for a parser:

- The live file has an `extensions` key (empty array) that `registry.schema.json` does not allow. Do not validate strictly.
- `license` is free text in practice: `proprietary`, `Proprietary`, `Apache 2.0`, `Apache-2.0`.
- There is no category, popularity, verified flag, capability list, auth type or download size.

### Agents in the index today

Source: live `registry.json`. The auth column comes from the registry's own [nightly protocol matrix](https://github.com/agentclientprotocol/registry/blob/main/.protocol-matrix/latest.md) of 2026-12-31, not from the index.

Totals: 22 binary only, 19 npx only, 3 binary and npx, 2 uvx. All 46 have an icon. All 25 binary entries have a `darwin-aarch64` build.

| id | Name | Version | Distribution | Auth types | Licence |
| --- | --- | --- | --- | --- | --- |
| `amp-acp` | Amp | 0.15.0 | binary | terminal | Apache-2.0 |
| `antigravity-acp` | Google Antigravity | 1.6.2 | binary | agent, terminal | proprietary |
| `auggie` | Auggie CLI | 1.3.1 | npx `@augmentcode/auggie@1.3.1 --acp` | terminal | proprietary |
| `autohand` | Autohand Code | 0.9.16 | binary | terminal | Apache-2.0 |
| `bob` | Bob | 2.2.0 | npx `@ibm/bob@2.2.0 acp` | agent | proprietary |
| `claude-acp` | Claude Agent | 0.120.1 | binary; npx `@agentclientprotocol/claude-agent-acp@0.120.1` | terminal | proprietary |
| `cline` | Cline | 3.0.77 | npx `cline@3.0.77 --acp` | agent | Apache-2.0 |
| `codebuddy-code` | Codebuddy Code | 2.192.0 | npx `@tencent-ai/codebuddy-code@2.192.0 --acp` | agent | Proprietary |
| `codex-acp` | Codex | 2.18.0 | npx `@agentclientprotocol/codex-acp@2.18.0` | agent | Apache-2.0 |
| `cortex-code` | Cortex Code | 1.0.73 | binary (no sha256) | probe failed | proprietary |
| `corust-agent` | Corust Agent | 0.6.0 | binary (no sha256) | agent | GPL-3.0-or-later |
| `crow-cli` | crow-cli | 0.1.56 | binary | terminal | MIT |
| `cursor` | Cursor | 2026.12.29 | binary (no sha256) | agent | proprietary |
| `deepagents` | DeepAgents | 0.1.7 | npx `deepagents-acp@0.1.7` | not probed (quarantined) | MIT |
| `devin` | Devin | 3000.18.13 | binary (no sha256) | agent, terminal | proprietary |
| `dimcode` | DimCode | 0.5.50 | npx `dimcode@0.5.50 acp` | terminal | proprietary |
| `dirac` | Dirac | 0.6.9 | npx `dirac-cli@0.6.9 --acp` | agent, env_var, terminal | Apache-2.0 |
| `factory-droid` | Factory Droid | 1.44.1 | npx `droid@1.44.1 exec --output-format acp-daemon` | agent | proprietary |
| `fast-agent` | fast-agent | 0.10.66 | uvx `fast-agent-acp==0.10.66 -x` | not probed (quarantined) | Apache 2.0 |
| `gemini` | Gemini CLI | 0.74.1 | npx `@google/gemini-cli@0.74.1 --acp` | agent | Apache-2.0 |
| `github-copilot-cli` | GitHub Copilot | 1.0.129 | npx `@github/copilot@1.0.129 --acp` | terminal | proprietary |
| `gitlab-duo` | GitLab Duo | 10.11.0 | binary | agent | MIT |
| `glm-acp-agent` | GLM Agent | 1.21.1 | npx `glm-acp-agent@1.21.1` | agent, env_var | Apache-2.0 |
| `goose` | goose | 1.64.0 | binary | agent | Apache-2.0 |
| `grok-build` | Grok Build | 1.0.123 | npx `@xai-official/grok@1.0.123 agent stdio` | agent | proprietary |
| `harn` | Harn | 0.10.205 | binary | agent | Apache-2.0 |
| `junie` | Junie | 4327.12.0 | binary (no sha256) | agent, terminal | proprietary |
| `kilo` | Kilo | 7.8.32 | binary; npx `@kilocode/cli@7.8.32 acp` | terminal | MIT |
| `kimchi` | Kimchi | 1.72.0 | binary | agent, terminal | Apache-2.0 |
| `kimi` | Kimi CLI (Legacy) | 1.52.0 | binary | terminal | MIT |
| `kimi-code` | Kimi Code | 2.12.0 | npx `@moonshot-ai/kimi-code@2.12.0 acp` | terminal | MIT |
| `kiro` | Kiro CLI | 3.14.0 | binary (no Windows) | terminal | proprietary |
| `minimax-code` | MiniMax Code | 0.9.4 | npx `@minimax-ai/code-acp@0.9.4 acp` | env_var, terminal | MIT |
| `minion-code` | Minion Code | 0.1.44 | uvx `minion-code@0.1.44 acp` | not probed (quarantined) | AGPL-3.0 |
| `mistral-vibe` | Mistral Vibe | 3.2.10 | binary | agent, terminal | Apache-2.0 |
| `muse-code` | Muse Code | 1.5.5 | binary | agent | proprietary |
| `nova` | Nova | 1.1.72 | npx `@compass-ai/nova@1.1.72 acp` | terminal | proprietary |
| `opencode` | OpenCode | 2.7.0 | binary | terminal | MIT |
| `opencode-v2` | OpenCode (legacy ID) | 2.7.0 | binary | terminal | MIT |
| `pi-acp` | pi ACP | 0.0.36 | npx `pi-acp@0.0.36` | terminal | MIT |
| `poolside` | Poolside | 1.0.16 | binary | terminal | proprietary |
| `qoder` | Qoder CLI | 1.2.8 | npx `@qoder-ai/qodercli@1.2.8 --acp` | terminal | proprietary |
| `qwen-code` | Qwen Code | 0.35.1 | npx `@qwen-code/qwen-code@0.35.1 --acp` | terminal | Apache-2.0 |
| `sigit` | siGit Code | 1.7.13 | binary; npx `@smbcloud/sigit@1.7.13` | agent | Apache-2.0 |
| `stakpak` | Stakpak | 0.3.88 | binary (sha256 on 2 of 7 targets) | agent | Apache-2.0 |
| `vtcode` | VT Code | 0.96.14 | binary (sha256 on 1 of 5 targets) | not probed (quarantined) | MIT |

Entries that need special handling in the UI:

- `opencode-v2` is a generated alias for old installs. Its description tells users to pick `opencode`. Hide it from browsing and keep it resolvable.
- `kimi` is archived. Its description says to use Kimi Code.
- `github-copilot` (the language server) exists in the repo but is excluded from the default index. JetBrains gets that one instead of `github-copilot-cli`.
- Four agents are in [quarantine.json](https://github.com/agentclientprotocol/registry/blob/main/quarantine.json) and are still in the public index: `deepagents` (missing npm dependency), `fast-agent` (broken wheel), `minion-code` (Python dependency issue) and `vtcode` (missing Windows builds). Quarantine skips CI checks and version updates. It does not hide the agent from clients. The index does not carry the flag.

### Icons

Icons are 16x16 square SVG, monochrome, `currentColor` only, and CI enforces this ([CONTRIBUTING.md](https://github.com/agentclientprotocol/registry/blob/main/CONTRIBUTING.md)). They follow the theme, and there are no brand colours. An `<img>` tag will not inherit `currentColor`, so inline a sanitised SVG or use it as a CSS mask **[Inference]**.

### Version updates

- A workflow runs hourly (cron `17 * * * *`), checks npm, PyPI and GitHub releases, and commits to `main` ([workflow](https://github.com/agentclientprotocol/registry/blob/main/.github/workflows/update-versions.yml)). A push to an `agent.json` rebuilds the index.
- Agents without a GitHub `repository` may need manual pull requests for binary version bumps.
- The index holds only the latest version. There is no history, changelog or rollback data.
- Versions must match the package spec or URL, and `latest` is rejected. All 24 npx and uvx package specs in the index are pinned.

### Inclusion requirements

Sources: [CONTRIBUTING.md](https://github.com/agentclientprotocol/registry/blob/main/CONTRIBUTING.md), [AUTHENTICATION.md](https://github.com/agentclientprotocol/registry/blob/main/AUTHENTICATION.md).

- Add `<id>/agent.json` and `<id>/icon.svg` by pull request. CI checks the schema, version, URLs and icon.
- **Auth is mandatory.** CI launches the agent. The `initialize` response must contain `authMethods` with at least one of type `agent` or `terminal`. Environment-variable auth alone does not qualify.
- A licence URL is required. Missing OS families only cause a warning.
- Inclusion proves a working handshake. The docs describe no security review, so do not present listing as an endorsement **[Inference]**.

### Licence

The registry is Apache-2.0. Each agent has its own licence, and many are proprietary. The card should link `license_url`.

## 2. Distribution

### What a client must do

| Type | Install | Launch | Runtime |
| --- | --- | --- | --- |
| `binary` | Pick the platform key, download `archive`, verify `sha256` if present, extract, check `cmd` exists, set the executable bit | `<dir>/<cmd> <args>` with `env` | none |
| `npx` | Let npx fetch it, or install the package into a private folder | `npx <package> <args>` with `env` | Node.js |
| `uvx` | Let uvx fetch it | `uvx <package> <args>` with `env` | uv |

Platform keys: `darwin-aarch64`, `darwin-x86_64`, `linux-aarch64`, `linux-x86_64`, `linux-aarch64-musl`, `linux-x86_64-musl`, `windows-aarch64`, `windows-x86_64`. On musl, FORMAT.md tells clients not to fall back to the default Linux build.

Archive formats: `.zip`, `.tar.gz`, `.tgz`, `.tar.bz2`, `.tbz2`, or a raw binary. `gitlab-duo` and `muse-code` are raw binaries. The Muse Code URL has the filename in a query string, so take the type from the content, not the URL suffix **[Inference]**. `junie` launches a binary inside an `.app` bundle.

### Checksums

- `sha256` is optional. 113 of 150 binary targets have one.
- On Apple Silicon these have none: `cortex-code`, `corust-agent`, `cursor`, `devin`, `junie`, `stakpak`, `vtcode`.
- npx and uvx entries carry no checksum. You rely on npm or PyPI.
- The checksum comes from the same index as the URL. It protects against a changed download, not against a compromised index **[Inference]**.
- Zed fills gaps by asking GitHub for the release asset digest ([registry_archive.rs](https://github.com/zed-industries/zed/blob/main/crates/project/src/registry_archive.rs)).

### Sizes

The registry has no size field. HEAD requests for the `darwin-aarch64` archives gave 11 MB (Corust) to 575 MB (Muse Code). Others: Claude Agent 226 MB, Kiro 346 MB, Cursor 173 MB, OpenCode 115 MB, goose 52 MB. The card needs a real progress bar, and `content-length` supplies the total.

### How Zed does it (a good reference)

From [agent_server_store.rs](https://github.com/zed-industries/zed/blob/main/crates/project/src/agent_server_store.rs) and [agent_registry_store.rs](https://github.com/zed-industries/zed/blob/main/crates/project/src/agent_registry_store.rs):

- Caches the index and icons on disk, so the page works offline. Refreshes when the registry page opens, and otherwise at most once per hour.
- Installs lazily: "Install" only writes a settings entry. The download happens at first launch.
- Prefers binary over npx when both exist and the platform matches. It skips uvx agents completely, so fast-agent and Minion Code do not appear in Zed.
- Does not run `npx`. It installs the package into a private folder and runs its entry point with Node. It treats the registry version as a ceiling so npm's `min-release-age` setting is honoured.
- Uses its own Node.js when the system one is older than 22.
- Rejects a `cmd` that contains `..` or does not start with `./`.
- Keeps each version in its own folder. A lock stops cleanup from deleting a version that is still running.

### Update

Compare the installed version with the index, install the new version beside the old one, switch new sessions to it, and delete the old one when nothing uses it **[Inference, based on Zed and JetBrains]**. Some agents also update themselves. The registry disables that for Auggie and Factory Droid through `env`, so always pass `env`.

## 3. Protocol lifecycle (ACP v1)

Everything is JSON-RPC 2.0, UTF-8, one message per line over stdio. The client starts the agent as a subprocess. `stderr` is for logs ([transports](https://agentclientprotocol.com/protocol/v1/transports)).

### Order of calls

1. Spawn the process.
2. `initialize`: send `protocolVersion`, `clientCapabilities`, `clientInfo`. Receive `agentCapabilities`, `authMethods`, `agentInfo`.
3. Optional: `auth/status` if advertised.
4. `authenticate`, or a terminal login, if needed.
5. Optional: `session/options`, to show the model picker before a session exists.
6. `session/new`, `session/load` or `session/resume`.
7. `session/prompt`, with `session/update` notifications until the response arrives with a `stopReason`.
8. `session/close`, then close `stdin`.

### Stable or not

Checked against [schema/v1/meta.json](https://github.com/agentclientprotocol/agent-client-protocol/blob/main/schema/v1/meta.json) and [meta.unstable.json](https://github.com/agentclientprotocol/agent-client-protocol/blob/main/schema/v1/meta.unstable.json). "Gated" means that the agent must advertise it.

| Feature | Method or update | Status in v1 | Gate |
| --- | --- | --- | --- |
| Handshake | `initialize` | Stable | baseline |
| Auth | `authenticate` | Stable | baseline |
| Terminal auth | `authMethods[].type: "terminal"` | Stable since 2026-08-20 | client `auth.terminal` |
| Log out | `logout` | Stable | `auth.logout` |
| Auth status | `auth/status`, `auth/status_update` | Stable since 2026-12-07 | `auth.status` |
| New session, prompt, cancel | `session/new`, `session/prompt`, `session/cancel` | Stable | baseline |
| Load with history replay | `session/load` | Stable | `loadSession` |
| Resume without replay | `session/resume` | Stable since 2026-04-22 | `sessionCapabilities.resume` |
| List | `session/list` | Stable since 2026-03-09 | `sessionCapabilities.list` |
| Close, delete, rename | `session/close`, `session/delete`, `session/set_title` | Stable (set_title since 2026-12-09) | per capability |
| Options before a session | `session/options` | Stable since 2026-12-15 | `sessionCapabilities.options` |
| Config options | `session/set_config_option`, `config_option_update` | Stable since 2026-02-04 | present in the response |
| Modes | `session/set_mode`, `current_mode_update` | Stable, will be removed | present in the response |
| Permission | `session/request_permission` | Stable | baseline |
| Plans | `plan`; `plan_update` and `plan_removed` | Stable | client `plan` for the last two |
| Slash commands | `available_commands_update` | Stable | none |
| Usage and cost | `usage_update` | Stable | none |
| Subagents, notices, compaction | several updates | Stable | client capability for each |
| Questions to the user | `elicitation/create` | Stable since 2026-07-24 | client `elicitation` |
| Extra folders, system prompt | fields on session setup | Stable | per capability |
| Client file system and terminal | `fs/*`, `terminal/*` | Stable in v1, **removed in v2** | client capability |
| Cancel any request | `$/cancel_request` | Stable, optional | none |
| Fork, archive, status | `session/fork`, `session/archive`, `session/status` | Unstable (Draft) | capability |
| Quotas | `quota/status` | Unstable (Draft) | `quota` |
| LLM provider override | `providers/*` | Unstable (Draft) | `providers` |
| MCP over ACP | `mcp/message` | Unstable (Draft) | `mcpCapabilities.acp` |
| Set model directly | `session/set_model` | Not in either schema; use config options | none |

### Authentication

Source: [authentication](https://agentclientprotocol.com/protocol/v1/authentication).

- **`agent`** (the default when `type` is missing): call `authenticate` with the `methodId`. The agent runs its own login, usually a browser OAuth flow with a local callback server.
- **`terminal`**: do not call `authenticate`. Run the same agent command with the method's `args` appended and its `env` applied, in a real interactive terminal. Exit code 0 means success. Then restart and re-initialise the agent.
- An agent may offer `terminal` methods only if the client advertises `auth.terminal: true`. In the matrix, 17 agents (18 entries with the OpenCode alias) offer only `terminal`, including Claude Agent, OpenCode and GitHub Copilot. **An embedded terminal is therefore required, not optional.**
- `env_var` still appears in three agents' responses (Dirac, GLM Agent, MiniMax Code), but it is not in the v1 schema. Ignore unknown types.
- Error `-32000` means authentication is required.
- `auth/status` returns `authenticated`, `unauthenticated`, `not_required` or `unknown`, plus account labels for display. `authenticated` does not prove that the credentials work. The capability is three weeks old, so treat it as a bonus.

### Sessions

- `cwd` must be absolute. One agent process can run several sessions.
- `load` replays the whole history as updates. `resume` does not, so the client must have its own copy.
- In the nightly matrix, `session/list` worked without sign-in for 30 of 43 agents, `session/resume` for 16 and `session/fork` for 14. Others need sign-in first.
- On `load` and `resume`, send `mcpServers` and any extra folders again. They are not restored for you.

### Prompt, updates and permissions

- Text and resource links always work. Images, audio and embedded files depend on `promptCapabilities`.
- A turn ends with a stop reason such as `end_turn`, `max_tokens` or `cancelled` ([prompt turn](https://agentclientprotocol.com/protocol/v1/prompt-turn)).
- Permission options have a kind (`allow_once`, `allow_always`, `reject_once`, `reject_always`) and a label written by the agent. Render the agent's list. The agent, not the client, remembers "always" decisions.
- On cancel, send `session/cancel` and answer every open permission request with `cancelled`.
- Treat the tool call `title` as untrusted text, and show the full command and paths ([tool calls](https://agentclientprotocol.com/protocol/v1/tool-calls)).

### Models, modes and config options

- `configOptions` is an ordered list of `select` or `boolean` controls with an optional category: `mode`, `model`, `model_config`, `speed`, `thought_level`.
- Render whatever arrives, in the given order. Do not hardcode model names. Every change returns the complete list, because options depend on each other.
- If both `configOptions` and `modes` are present, use `configOptions` only ([config options](https://agentclientprotocol.com/protocol/v1/session-config-options)).

### File system and terminal methods

They are optional, and v2 removes them because adoption was low ([RFD](https://agentclientprotocol.com/rfds/v2/client-filesystem-terminal-capabilities)). For an app that is not an editor, start with both set to `false` **[Inference]**. This does not affect `auth.terminal`, which is separate.

### ACP v2

- Preview since 2026-11-20. "Ready to build on" but "not frozen" ([announcement](https://agentclientprotocol.com/announcements/acp-v2-preview)).
- Main changes: a prompt response no longer means the end of the turn, all updates are patched by ID, session list, resume and close become baseline, modes and `fs`/`terminal` methods are gone.
- Only Amp, Claude Agent and Codex answered v2 in the matrix.
- Zed keeps v2 behind a feature flag and falls back to v1.
- Recommendation **[Inference]**: ship v1. Model the session internally the v2 way (state separate from prompt, items keyed by ID), so that v2 is an adapter and not a rewrite.

## 4. MCP servers from client to agent

Source: [session setup, MCP servers](https://agentclientprotocol.com/protocol/v1/session-setup#mcp-servers).

`mcpServers` is an array on `session/new`, `session/load` and `session/resume`.

| Transport | Shape | Support |
| --- | --- | --- |
| stdio | `{ name, command, args[], env[{name, value}] }` | Every agent **must** support it |
| HTTP | `{ type: "http", name, url, headers[{name, value}] }` | Only if `mcpCapabilities.http` |
| SSE | `{ type: "sse", name, url, headers[] }` | Only if `mcpCapabilities.sse`. Deprecated, gone in v2 |
| ACP | `{ type: "acp", name, serverId }` | Draft, only if `mcpCapabilities.acp` |

**Auth headers can be passed.** The spec's own HTTP example sends `Authorization: Bearer token123`. For stdio, secrets go in `env`.

What ACP does not give you:

- No OAuth handling. The client gets the token and puts it in the header.
- No method to change MCP servers in a running session. A new token or server needs a new, loaded or resumed session.
- No standard per-server status. An agent may send a `notice`, but nothing guarantees it.
- The registry does not say who supports HTTP. Read it from `initialize`.

Source code confirms HTTP support for the two main adapters: [Claude Agent](https://github.com/agentclientprotocol/claude-agent-acp) advertises `http`, `sse` and `acp`. [Codex](https://github.com/agentclientprotocol/codex-acp) advertises `http`, not `sse`, and forwards headers.

Zed sends stdio servers to every agent, sends HTTP servers with their configured headers only when the agent advertises HTTP, and silently drops them otherwise ([v1.rs](https://github.com/zed-industries/zed/blob/main/crates/agent_servers/src/acp/v1.rs)). Agents may also read their own native MCP config, so a server can appear twice.

### Consequence for the integrations tab **[Inference]**

There are two designs:

- **Direct.** Send each server as configured. Simple, but tokens reach every agent process, expire mid-session, and HTTP servers fail for agents without HTTP.
- **Local gateway (recommended).** The app holds the credentials and runs one MCP gateway on loopback. Agents with HTTP get `http://127.0.0.1:<port>/...` with a per-session token. The others get a small stdio bridge command that connects to the same gateway. The app refreshes OAuth tokens centrally, can turn servers on or off per agent, and can log calls.

Start with direct if you want to ship quickly, but keep the server list and the "what we send to this agent" step separate, so that the gateway can replace it. The spec also asks clients to keep credentials in the OS secret store, and to get approval before sending a stdio server that came from workspace files.

## 5. Remote ACP

- **Status: Draft.** The spec says that stdio is the only defined transport and links the [Streamable HTTP and WebSocket RFD](https://agentclientprotocol.com/rfds/streamable-http-websocket-transport). The v2 Preview does not include it either. A [Transports Working Group](https://agentclientprotocol.com/announcements/transports-working-group) has existed since 2026-04-22.
- **Shape of the proposal:** one `/acp` endpoint. HTTP mode uses POST plus long-lived SSE streams over HTTP/2, with `Acp-Connection-Id` and `Acp-Session-Id` headers. A WebSocket upgrade works on the same endpoint. Clients must support both and must keep cookies.
- **Limits in v1:** no replay of messages lost during a disconnect. Reconnect with `session/load`. ACP authentication does not cover transport access, so you need your own token.
- **SDKs:** Rust has the [`agent-client-protocol-http`](https://github.com/agentclientprotocol/rust-sdk/tree/main/src/agent-client-protocol-http) crate, 5.10.0, client and server. TypeScript has it under `experimental/http-client`, `experimental/ws-client` and `experimental/server`.

What people use today:

- [`goose serve`](https://github.com/block/goose/blob/main/documentation/docs/guides/remote-goose-server.md): HTTP and WebSocket ACP server on port 3284, with a shared secret and optional TLS. goose Desktop has an "External Backend (ACP)" setting.
- stdio-to-WebSocket bridges. [ACP UI](https://github.com/formulahendry/acp-ui) connects to `ws://` or `wss://` with a bearer token and recommends `@rebornix/stdio-to-ws`. [`acp-ws-bridge`](https://docs.rs/crate/acp-ws-bridge/latest) does the same for Copilot CLI.
- Running the agent on the remote machine and carrying stdio over SSH. Zed runs external agents on the remote host for remote projects. For your app, `ssh host <agent command>` as a custom agent works with plain stdio **[Inference]**. Terminal login is a problem there: the spec says not to offer it when a remote shell re-parses the arguments.

Recommendation **[Inference]**: put a transport interface in the design now, ship stdio only, and add SSH before HTTP.

## 6. How existing clients present agents

### Zed

Sources: [docs](https://zed.dev/docs/ai/external-agents), [agent_registry_ui.rs](https://github.com/zed-industries/zed/blob/main/crates/agent_ui/src/agent_registry_ui.rs), [conversation_view.rs](https://github.com/zed-industries/zed/blob/main/crates/agent_ui/src/conversation_view.rs), [external_agents_page.rs](https://github.com/zed-industries/zed/blob/main/crates/settings_ui/src/pages/external_agents_page.rs).

- **Registry page** "ACP Registry": search box "Search agents...", filters All / Installed / Not Installed, one-column cards.
- **Card:** icon, name, `v` version, description, `ID: ...`, icon links to repository, website and licence. One button: `Install`, `Remove`, `Installed` (disabled, for a custom agent with the same ID) or `Unavailable` with "Not supported on this platform".
- **No progress on the card.** The thread shows "Installing 1.2.3…".
- **Update:** a banner in an empty thread, "New Version Available", with the button "Update to v1.2.3". It is hidden once the thread has messages.
- **Auth:** a callout in the thread, "Authenticate to Codex", with one button per method. While it runs: "Authenticating to Codex…". The agent menu has the account label, "Reauthenticate", "Log Out" and "Reload Agent".
- **Errors:** "Failed to Install X", "X Exited" (with stderr), "Error Loading X".
- **Custom agents:** Settings > External Agents > `Add Agent` > `Install from Registry` or `Add Custom Agent`. The form has name, command, arguments and environment variables.
- Removing an agent does not delete its downloads or sign the user out.

### JetBrains

- **AI Assistant** ([docs](https://www.jetbrains.com/help/ai-assistant/acp.html)): "Install From ACP Registry" in the chat mode menu, or Settings > Tools > AI Assistant > Agents. It downloads Node.js or Python if needed. A blue dot marks an available update, and the user clicks "Update". Per-agent switches: "Pass custom MCP servers" and "Pass IntelliJ MCP server". It can detect agents already installed on the machine and offers "Add to configuration".
- **Air in IDEs** ([docs, Japanese page](https://www.jetbrains.com/ja-jp/help/air/air-in-ides-manage-agents.html)): sections Featured, Installed and Available. Agents update automatically in the background by default, running sessions keep their version, and there are "Update" and "Update all" buttons when auto-update is off. Some agents stay inactive until the user accepts their terms. Each agent has an on/off toggle and a menu with "Check for Updates", "Uninstall", "Open Website" and "View Terms of Service".
- **Custom agents:** `~/.jetbrains/acp.json`, with `agent_servers.<name>.{command, args, env}` and the MCP switches `use_idea_mcp` and `use_custom_mcp`.

### Others

- **ACP UI** ([README](https://github.com/formulahendry/acp-ui)): a preconfigured agent list in a JSON file, no registry. It has an auth method dialog, an environment variable editor for each agent, a startup progress view and a traffic monitor.
- **goose Desktop:** a form for one remote backend, with URL, remote folder, secret and certificate fingerprint.
- The official [clients page](https://agentclientprotocol.com/get-started/clients) lists dozens of desktop workspaces that run several agents side by side in Git worktrees. The idea is crowded, so the registry list alone will not set the app apart **[Inference]**.

### Patterns worth copying **[Inference]**

- Separate "browse" (registry) from "manage" (installed).
- Show sign-in state on the installed card. Zed's settings page cannot show connection state, which is a gap you can fill.
- Update without interrupting running sessions.
- Put logs and stderr one click away from every error.

## 7. States an agent card needs

This model is my design **[Inference]**, built from the protocol and the clients above. Use three independent axes rather than one long enum.

### Axis A: installation

| State | Card shows | Action |
| --- | --- | --- |
| Not installed | version, distribution type, licence | Install |
| Unavailable on this platform | reason | none, disabled |
| Runtime missing | "Needs Node.js" or "Needs uv" | Set up runtime |
| Queued or downloading | progress in MB, or a spinner for npx and uvx | Cancel |
| Verifying and extracting | step label | none |
| Install failed | short reason (network, checksum, missing command) | Retry, View log |
| Installed | installed version | Open |
| Update available | installed and new version | Update |
| Updating | progress; old version still usable | none |
| Update ready, in use | "New sessions use 1.2.3" | Restart agent |
| Removing | spinner | none |
| No longer in registry | warning; keeps working | Remove |

### Axis B: connection and auth (installed agents only)

| State | Trigger | Action |
| --- | --- | --- |
| Not checked | never launched | Check or Start |
| Starting | spawn and `initialize` | Cancel |
| Sign-in required | `auth/status` = `unauthenticated`, or error `-32000` | one button per auth method |
| Signing in: browser | `authenticate` pending | Cancel, "Finish in your browser" |
| Signing in: terminal | login process running | embedded terminal |
| Sign-in failed | error, or exit code not 0 | Retry, Other method |
| Ready, with account | `authenticated` | New session; Log out if supported |
| Ready, no account needed | `not_required` | New session |
| Sign-in unknown | no `auth.status`, or `unknown` | New session, and handle `-32000` |
| Incompatible | no shared protocol version | Update agent |
| Crashed | process exited | Restart, View log |

### Axis C: user settings and labels

- Enabled or disabled.
- Source: Registry, Custom, or Found on this machine.
- Badges: Legacy, No checksum, Proprietary licence, Terms not accepted.
- Integrations: "Gets 5 of 7 servers", with the reason for the other two.

### Page-level states

Loading, loaded, offline with cached data ("Last updated 2 h ago"), failed with no cache, no search results, nothing installed.

### Minimum set for the mockups

1. Not installed
2. Downloading 45%
3. Sign-in required, with two methods
4. Signing in through a terminal
5. Ready, with an account label
6. Update available
7. Install failed
8. Unavailable on this platform
9. Custom agent
10. Crashed

Good real examples: **Claude Agent** (binary, terminal sign-in, 226 MB), **Codex** (npx, browser sign-in), **Mistral Vibe** (binary, two sign-in types), **fast-agent** (uvx, runtime missing), **Kiro CLI** (unavailable on Windows), **Kimi CLI** (legacy).

## 8. Gotchas

1. **"Installed" does not mean "works".** Four quarantined agents are in the index, and Cortex Code failed the latest nightly launch.
2. **Auth is unknown until launch.** The card cannot show the sign-in type before the first start. You could read the nightly matrix file, but it is not a published API.
3. **A session can start without sign-in and still fail.** Claude Agent, Amp and OpenCode accepted `session/new` in the matrix, which runs with an empty sandbox home folder. Expect the auth error later, on the first prompt **[Inference]**. Handle `-32000` on every call.
4. **You need a real terminal** for sign-in, even if the chat UI never shows one.
5. **After a terminal login, restart the agent.** Running sessions on that process are affected, so use a separate process for login checks.
6. **Desktop apps on macOS do not get the shell's `PATH`.** `npx`, `uvx`, `node` and MCP commands may not be found. Bundle or manage Node and uv, or resolve the login shell environment **[Inference]**.
7. **npx has no progress** and may be slow or fail offline at every launch. Install into a private folder as Zed does.
8. **An npm package can run install scripts** on the user's machine. The registry gives no protection against that **[Inference]**.
9. **Agents run with the user's full rights.** Permission requests are voluntary on the agent's side. Only a sandbox or container enforces anything.
10. **Capabilities differ a lot.** Hide history, delete, rename, fork and images per agent, based on `initialize`.
11. **Session history lives in each agent.** Keep your own transcript store. `session/load` can be missing, and `resume` does not replay.
12. **IDs change.** Store the registry ID, and expect aliases such as `opencode-v2` and renames such as `github-copilot` to `github-copilot-cli`.
13. **Updates arrive constantly.** With 46 agents checked hourly, a badge for each update becomes noise. Update silently by default, with an option to pin.
14. **Subscription terms are the agent vendor's matter.** JetBrains hides Claude's own login in its index (`--hide-claude-auth`) and leaves Gemini CLI out of Air. I did not find the reasons. Check vendor terms before you distribute the app.
15. **Do not log auth accounts, MCP headers or environment values.** The spec says so, and a traffic inspector would expose them.

## 9. Not verified

- No agent was run, so launch commands, login flows and MCP behaviour are not confirmed in practice.
- MCP over HTTP support is confirmed only for Claude Agent and Codex, from source. The nightly matrix does not record it for the others.
- Which agents implement `auth/status`, `logout` and `session/options`. The matrix does not test them.
- Whether unsigned binaries trigger Gatekeeper on macOS. It depends on how the app downloads them.
- JetBrains details come from an automated reading of their help pages. I did not see the UI. Exact wording may differ, and the two products behave differently.
- The JetBrains registry blog post returned 403. The `acpremote` page did not load. The Qwen Code remote design page returned 404.
- When remote ACP will be stabilised. I found no date.
- Minimum Node.js or Python version per agent. The registry does not state one.
