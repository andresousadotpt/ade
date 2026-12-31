# Remote servers: running agents on your own machines

> **Changed later:** project secrets now go in the encrypted store, not in a server file. See [19](19-environment-and-secrets.md).

Research date: 31 December 2026. Scope: one developer, several machines they own, one desktop client, agents driven over ACP.

**How to read this report.** Linked statements come from the linked source. **[Inference]** marks my own reasoning. Source code was read at the commits listed in [Sources and versions](#sources-and-versions). Nothing was installed or run, and no server was contacted. [What I could not verify](#what-i-could-not-verify) lists the gaps.

## Recommendation

**Changed after this report was written:** the app connects to each server directly over Tailscale. SSH only installs the server. The advice below to carry live traffic through an SSH tunnel no longer applies. The rest still does. See [the plan](../README.md).

**Architecture: one ADE daemon per machine, including the local one.** The daemon is the ACP client. It starts agents as stdio child processes, owns every session, writes the event log, and holds permission requests until someone answers. The desktop app is a thin client that shows and controls sessions. It never talks ACP to a remote agent directly.

**Connection for v1: the system `ssh` binary, forwarding a local Unix socket to the daemon's Unix socket.** SSH also installs, starts, and updates the daemon. The daemon opens no network port. There is no relay, no account, and no pairing code.

```text
Desktop app (thin client)
  |  ADE protocol: snapshot, then numbered events; JSON over WebSocket
  |  carried by: ssh -N -L <local.sock>:<remote.sock> <host>
  v
ADE daemon on each machine   socket: ~/.ade/run/server.sock (0600)
  |- session store and event log (SQLite)
  |- git worktrees, terminals, files, ports, metrics
  |- permission inbox
  `- ACP over stdio --> claude-agent-acp, codex-acp, opencode, ...
```

Reasons, in order of weight:

1. **ACP has no finished remote transport.** Stdio is the [only transport the protocol defines](https://agentclientprotocol.com/protocol/v2/transports). The HTTP and WebSocket proposal does [not replay messages missed while disconnected](https://agentclientprotocol.com/rfds/streamable-http-websocket-transport). A client that sleeps would lose output.
2. **The closest comparable product does this.** Emdash also drives ACP agents. It runs a [workspace server on the remote machine and connects over an SSH-forwarded Unix socket](https://github.com/generalaction/emdash/blob/847cd505147b9586a318df1698ad6ea233186f96/agents/architecture/workspace-server.md).
3. **SSH solves four problems at once:** reaching the host, proving identity, encryption, and installation. Each other option leaves at least one for you to build. (See [Transport](#2-transport-and-connectivity).)
4. **Tailscale needs no code.** A tailnet name is just another SSH host. That covers a home machine or Mac mini behind NAT.

**What v1 leaves out:** phone and browser clients, a relay, direct WebSocket/TLS, Windows servers, containers, and moving a live session. The daemon design allows all of them later.

## 1. How others do it

### Pattern summary

Three patterns appear, and they differ in who owns the session.

| Pattern | Who does it | Session survives client disconnect? |
| --- | --- | --- |
| **Remote helper tied to the client** | Zed | For a short time only |
| **Independent daemon on your machine** | Emdash, T3 Code, Paradev (formerly Superset), VS Code Agent Host, Codex, OpenCode, Happy | Yes |
| **Vendor cloud controls the session** | Cursor, Conductor Cloud, Coder Agents, Claude Remote Control (transcript only) | Yes, but the vendor holds state |

The market has moved to the second pattern. VS Code [moved sessions into a separate Agent Host](https://code.visualstudio.com/blogs/2026/08/26/agent-host-architecture) because closing a window stopped the agent.

### Closest comparables

| | Add a server | Install | Transport | Auth or pairing | After client disconnect | Isolation |
| --- | --- | --- | --- | --- | --- | --- |
| **Emdash** | [Form: name, host, port, user; or pick an SSH config alias](https://emdash.com/docs/remote-development/ssh-connections) | [Desktop runs a version-pinned, checksum-verified script over SSH](https://github.com/generalaction/emdash/blob/847cd505147b9586a318df1698ad6ea233186f96/agents/architecture/workspace-server.md) | Unix socket forwarded over SSH | Password, key, or SSH agent | Daemon lives independently; client reconnects | [New worktree, existing workspace, or repository root](https://emdash.com/docs/remote-development/remote-projects) |
| **T3 Code** | [Settings > Environments > Add environment > SSH](https://github.com/pingdotgg/t3code/blob/7a6d7015ab560d122a567ca6b53b49a93483e0ce/docs/user/remote-access.md), or a pairing link, or T3 Connect | Host downloads its runtime; or `t3 up` | [Loopback HTTP server](https://github.com/pingdotgg/t3code/blob/7a6d7015ab560d122a567ca6b53b49a93483e0ce/packages/ssh/src/tunnel.ts#L1275) via `ssh -L`, LAN, Tailscale HTTPS, or a relay-brokered tunnel | SSH, then a pairing token; one-time links; QR | Server started with `nohup`; optional systemd or LaunchAgent service | Worktrees |
| **Paradev** (Superset renamed) | [Settings > Hosts > Set up a host over SSH](https://github.com/superset-sh/superset/blob/e5e4d9a1661d3332a766e542e892797e5368b5b9/apps/docs/content/docs/remote-access.mdx) | [`paradev hosts add me@box`](https://github.com/superset-sh/superset/blob/e5e4d9a1661d3332a766e542e892797e5368b5b9/apps/docs/content/docs/cli/cli-reference.mdx) installs, signs in, and registers a service | Vendor relay; host binds to loopback | Vendor account; API key sent over SSH stdin | [Agents live in a separate terminal daemon](https://github.com/superset-sh/superset/blob/e5e4d9a1661d3332a766e542e892797e5368b5b9/apps/docs/content/docs/keep-agents-running.mdx) and survive a host-service stop | Worktrees |
| **OpenCode** | "Host or SSH command" field, or an HTTP address | [Reuses a running service, then an installed CLI, then installs one](https://github.com/anomalyco/opencode/blob/a90d7121ba3a903317386641cd76447a3810ca51/packages/desktop/plugins/ssh/bootstrap.js) | HTTP server through an SSH tunnel, or direct HTTP | SSH plus server password; [single-use pairing code](https://opencode.ai/docs/server/) | Remote session preserved | Not checked |
| **VS Code Agent Host** | [Environment picker > SSH or Dev Tunnels](https://code.visualstudio.com/docs/agents/run/remote-agent-sessions) | VS Code installs its CLI on connect | [Agent Host Protocol: JSON-RPC over WebSocket](https://code.visualstudio.com/docs/agents/concepts/agent-host) | SSH, or GitHub/Microsoft sign-in | Host and tasks keep running. A standalone host exits about five minutes after the last client leaves | Dev Container option |
| **Codex** | [A concrete alias in `~/.ssh/config`](https://learn.chatgpt.com/docs/remote-connections); or QR pairing for phones | You install and sign in; the app starts the server over SSH | App server over SSH; vendor relay for phones | SSH; same ChatGPT account for the relay | [Detached daemon with its own updater](https://github.com/openai/codex/blob/cfbdbdcc4a6308425c91e70d30fca332f1bdd530/codex-rs/app-server-daemon/README.md) (experimental) | Handoff creates or reuses a worktree |
| **Claude Desktop SSH** | [Dialog: SSH host, Test connection, then folder](https://code.claude.com/docs/en/desktop-ssh) | Installs Claude Code and a helper in `~/.claude/remote/` | `ssh` | Your SSH config; Desktop signs Claude in remotely | Task can continue, with important limits (see below) | Optional worktree folder |

### Other products

| | What matters for the ADE |
| --- | --- |
| **Zed** | [Runs system `ssh`, installs a matching server in `~/.zed_server`](https://zed.dev/docs/remote-development). The server [exits after 10 minutes with no connection](https://github.com/zed-industries/zed/blob/a83ce67129ca2ba66addf5f5707cd2aa775f9f5b/crates/remote_server/src/server.rs#L441), and the client [gives up after three reconnect attempts](https://github.com/zed-industries/zed/blob/a83ce67129ca2ba66addf5f5707cd2aa775f9f5b/crates/remote/src/remote_client.rs#L193). A source comment says the [remote client launches agents itself](https://github.com/zed-industries/zed/blob/a83ce67129ca2ba66addf5f5707cd2aa775f9f5b/crates/project/src/agent_server_store.rs#L209). **[Inference]** Zed's model suits editing, not overnight agents. |
| **VS Code Remote SSH and Tunnels** | SSH: [the host downloads the server; if that fails, the client downloads and copies it](https://code.visualstudio.com/docs/remote/ssh). Tunnels: [outbound to Azure, SSH inside for end-to-end encryption, same account on both ends, 10 tunnels per account](https://code.visualstudio.com/docs/remote/tunnels). |
| **JetBrains** | [Direct connection with TLS 1.3, no relay](https://www.jetbrains.com/help/idea/faq-about-remote-development.html). The client build is fetched to match the backend. |
| **Claude Remote Control** | [Outbound HTTPS only; no inbound ports](https://code.claude.com/docs/en/remote-control#connection-and-security). The transcript is stored on Anthropic servers. Server mode offers `--spawn same-dir`, `worktree`, or `session`, with 32 sessions by default. Requires a subscription login, not an API key. |
| **Cursor self-hosted** | `worker start` [opens an outbound connection; the agent loop stays in the vendor cloud and only tools run on your machine](https://docs.grok.com/build/agents-window/cloud-agent/self-hosted/my-machines.md). Cursor's documentation URL now redirects to that address. This does not fit an ACP client. |
| **Coder** | [Coder Tasks was deprecated in v2.34 and has been removed](https://coder.com/docs/coder-agents/tasks-to-chats-migration.md). Its successor runs the agent loop in the control plane, so [model credentials never enter the workspace](https://coder.com/docs/ai-coder/tasks). |
| **Conductor** | Local, or its own cloud. The FAQ says you [cannot use your own cloud machines yet](https://www.conductor.build/docs/cloud/faq). |
| **Happy** | The relay is [blind to content: clients encrypt before upload](https://github.com/slopus/happy/blob/95790303de063fdc77868914b0ed2f29f911c15c/docs/encryption.md). Phones pair by [QR code with an emoji check](https://github.com/slopus/happy/blob/95790303de063fdc77868914b0ed2f29f911c15c/docs/desktop-pairing.md). The best reference if you add a phone client. |
| **Vibe Kanban** | [Shutting down](https://github.com/BloopAI/vibe-kanban/blob/main/README.md). Remote access now needs a [self-hosted cloud and relay](https://github.com/BloopAI/vibe-kanban/blob/main/docs/remote-access.mdx). A warning about depending on a small vendor's relay. |
| **Ona (Gitpod)** | [AWS or GCP runners, Enterprise only](https://ona.com/docs/ona/runners/overview.md). [OpenAI announced a deal to acquire it](https://openai.com/index/openai-to-acquire-ona). Not relevant to personal machines. |
| **Daytona** | Search results say you can supply your own runner machines, but the documentation page returned "not found" when I opened it. This is sandbox infrastructure, not a client for your own hosts. |
| **Sculptor, Omnara** | I found no official documentation of a remote backend for Sculptor. Search results describe Omnara as local sessions plus cloud sandboxes; its documentation pages returned "not found". Neither changes the recommendation. |

### Lessons to copy

- **Accept what people already type.** Take `devbox`, `user@host`, or a full `ssh -p 2222 ...` command. Claude Desktop and OpenCode accept all three; Paradev accepts the first two.
- **Use the system `ssh`.** You inherit config aliases, keys, agents, `ProxyJump`, and hardware keys. Emdash used a library instead, and its [SSH notes](https://github.com/generalaction/emdash/blob/847cd505147b9586a318df1698ad6ea233186f96/agents/risky-areas/ssh.md) list the host-key, address-selection, and proxy handling it had to rebuild.
- **Never start a second daemon by accident.** T3 Code's launch script uses locks and ownership checks for this. Emdash never restarts a daemon that is running but slow, and pauses after 3 automatic starts in 10 minutes.
- **"SSH works" is not "the server is ready".** Emdash's docs [say so directly](https://emdash.com/docs/remote-development/machines). Show the two states separately.
- **Give one component sole control of reconnection.** Emdash wrote an [architecture decision](https://github.com/generalaction/emdash/blob/847cd505147b9586a318df1698ad6ea233186f96/docs/adr/0008-host-connection-supervisor.md) after stale "connected" states survived sleep and network loss.

## 2. Transport and connectivity

### ACP over HTTP and WebSocket: status

- **Not part of the protocol yet.** The [v2 transports page](https://agentclientprotocol.com/protocol/v2/transports) defines stdio only and says a remote transport is being specified. Custom transports are allowed.
- **Being worked on.** A [Transports Working Group](https://agentclientprotocol.com/announcements/transports-working-group) was announced on 22 April 2026. The [proposal](https://agentclientprotocol.com/rfds/streamable-http-websocket-transport) moved to "Active" on 2 July and was last revised on 30 October. The site still lists it under Draft.
- **Shape:** one `/acp` endpoint. Clients must support both Streamable HTTP and WebSocket. Servers may offer WebSocket only. Streamable HTTP requires HTTP/2.
- **SDK code exists.** Rust has an [`agent-client-protocol-http` crate](https://github.com/agentclientprotocol/rust-sdk/tree/63567678cabe3cc3e1a70667aca8f74ce1b7d9ac/src/agent-client-protocol-http) with client and server. TypeScript ships [HTTP and WebSocket examples](https://github.com/agentclientprotocol/typescript-sdk/tree/main/src/examples).
- **The gap that matters:** in v1 of the transport, missed messages are not replayed, and reconnect and liveness are the implementer's job. Resumability is deferred.
- **An unclear point:** the proposal says sessions survive disconnects, but its WebSocket section says the server cleans up "any associated sessions" on disconnect.

ACP v2 itself reached [Preview on 20 November 2026](https://agentclientprotocol.com/announcements/acp-v2-preview). It adds `replay_complete` and prompt idempotency keys. Whether two clients can use one session at once is still [up to each agent](https://agentclientprotocol.com/protocol/v2/session-setup#session-lifecycle).

**Consequence:** keep ACP between the daemon and the agent, on the same machine. Use a separate protocol between the app and the daemon.

### The app-to-daemon protocol

Microsoft's [Agent Host Protocol (AHP)](https://microsoft.github.io/agent-host-protocol/guide/ahp-and-acp) addresses exactly this layer. It describes itself as coordinating many clients over shared sessions, with ACP below it. A reconnecting client sends its last sequence number and receives missed actions or a fresh snapshot. Version 1.0.0 is dated [2 October 2026 and 1.1.0 is dated 12 November](https://github.com/microsoft/agent-host-protocol/blob/47e5e83367002182b13cbd5acb6587790edda77a/CHANGELOG.md). Session, chat, and terminal channels are [marked stable; port forwarding is early development](https://github.com/microsoft/agent-host-protocol/blob/47e5e83367002182b13cbd5acb6587790edda77a/docs/specification/versioning.md). Rust and TypeScript clients exist.

**[Inference] Decision: write a small ADE protocol that copies AHP's synchronisation rules, but do not adopt AHP in v1.** The daemon must also expose worktrees, machine metrics, installation, and updates. I found no AHP channel for metrics or worktree management. Translating ACP to AHP could also lose agent-specific detail. Carry the original ACP `session/update` payload inside each ADE event. This keeps an AHP adapter possible later. Test this decision with a short prototype before building screens on it, because it is the hardest one to reverse.

### Options compared

| | Reaches a home machine behind NAT | Install and update path | Auth you must build | Third party sees content | Clients supported | Verdict |
| --- | --- | --- | --- | --- | --- | --- |
| **SSH bootstrap and tunnel** | Only with a VPN, jump host, or open port | Yes, same channel | None | No | Desktop | **v1** |
| **Tailscale as the network under SSH** | Yes | Via SSH | None | No. [Direct and relayed paths are both end-to-end encrypted](https://tailscale.com/docs/reference/connection-types) | Desktop | **Recommend in setup help; no code** |
| **Tailscale Serve (HTTPS)** | Yes | No | Little: [identity headers](https://tailscale.com/docs/features/tailscale-serve), safe only if the daemon binds to loopback | No | Desktop, phone, browser | **First choice for a phone client** |
| **Direct WebSocket with TLS** | No | No | Everything: tokens, pairing, revocation, certificates | No | All | Avoid. Public attack surface |
| **Relay with end-to-end encryption** | Yes | No | Everything, plus key exchange and a hosted service | Metadata only, if built correctly | All | Only if this becomes a product |
| **Cloudflare Tunnel** | [Yes, outbound only](https://developers.cloudflare.com/cloudflare-one/networks/connectors/cloudflare-tunnel/) | No | Access policy with [service-token headers](https://developers.cloudflare.com/cloudflare-one/access-controls/service-credentials/service-tokens/) | **[Inference]** Yes, unless you add encryption: traffic is proxied at the edge | All | Acceptable fallback; not for v1 |

The Codex docs are a useful caution on direct WebSocket. They call that transport ["experimental and unsupported"](https://learn.chatgpt.com/docs/app-server.md) and note that non-loopback listeners currently accept unauthenticated connections by default.

### SSH implementation notes

- **Socket forwarding is standard OpenSSH.** [`LocalForward` accepts Unix sockets](https://man.openbsd.org/ssh_config), and the server's [`AllowStreamLocalForwarding` defaults to yes](https://man.openbsd.org/sshd_config). If a host disables it, show a clear error. Do not silently open a TCP port.
- **Detect dead links.** `ServerAliveInterval` [defaults to 0, which is off](https://man.openbsd.org/ssh_config). T3 Code uses [15 seconds with 3 misses](https://github.com/pingdotgg/t3code/blob/7a6d7015ab560d122a567ca6b53b49a93483e0ce/packages/ssh/src/tunnel.ts#L1846-L1849). Also send a protocol-level ping, because a live SSH link does not prove a live daemon.
- **Host keys.** Show the fingerprint on first connection. Refuse a changed key and explain it. Never offer a "connect anyway" button.
- **Turn off agent, port, and X11 forwarding** except the one socket. Claude Desktop [does the same](https://code.claude.com/docs/en/desktop-ssh#use-your-ssh-config-keys-or-a-jump-host).
- **Tailscale SSH is optional.** It removes key management, but its server runs only on [Linux and the open-source macOS build](https://tailscale.com/docs/features/tailscale-ssh). Its "check" mode can demand a browser sign-in, which will block silent reconnection.

## 3. What the daemon must do

| Job | v1 behaviour | Evidence or reason |
| --- | --- | --- |
| **Run agents** | Start each ACP agent as a stdio child. Record exit code and stderr. Restart only on user action | ACP clients [launch the agent as a subprocess](https://agentclientprotocol.com/protocol/v2/transports) |
| **Persist sessions** | Append each event with a per-server sequence number before sending it. Keep a current-state table for fast loading | T3 Code [commits events, projections, and receipts together, then notifies](https://github.com/pingdotgg/t3code/blob/7a6d7015ab560d122a567ca6b53b49a93483e0ce/docs/internals/01_architecture.md) |
| **Replay** | Client sends `lastSeq` and the log's ID. The daemon returns missed events, or a snapshot if too old | AHP's reconnect rule |
| **Accept prompts safely** | Every command carries a client-made ID. A repeat returns the first result | T3 Code [never replays mutations automatically](https://github.com/pingdotgg/t3code/blob/7a6d7015ab560d122a567ca6b53b49a93483e0ce/docs/internals/09_connection-runtime.md); ACP v2 added idempotency keys |
| **Worktrees** | One per session by default. Offer "work in the repository" as an explicit choice. Never delete a worktree with uncommitted changes without asking | Common to every comparable |
| **Terminals** | PTYs owned by the daemon, with bounded scrollback. Closing a tab only detaches | [Emdash](https://github.com/generalaction/emdash/blob/847cd505147b9586a318df1698ad6ea233186f96/agents/architecture/workspace-server.md) and Paradev |
| **Files** | List, read, diff, and write inside the workspace after resolving symlinks. Upload attachments | T3 Code [limits writes to the workspace root](https://github.com/pingdotgg/t3code/blob/7a6d7015ab560d122a567ca6b53b49a93483e0ce/docs/internals/04_environment-auth.md) |
| **Ports** | Detect listening ports started by a workspace. Forward on request with `ssh -L`. If the local port is busy, choose another and show the mapping | [Paradev's port behaviour](https://github.com/superset-sh/superset/blob/e5e4d9a1661d3332a766e542e892797e5368b5b9/apps/docs/content/docs/remote-access.mdx) |
| **Permission inbox** | Hold requests with no time limit. Show them on every client. First answer wins | See below |
| **Metrics** | CPU, memory, disk free, load, and per-session memory. Alert on low disk and memory pressure | T3 Code tracks [memory, disk, CPU, and I/O pressure](https://github.com/pingdotgg/t3code/blob/7a6d7015ab560d122a567ca6b53b49a93483e0ce/packages/contracts/src/resourceTelemetry.ts) |
| **Keep awake** | On a Mac or laptop, prevent idle sleep while an agent works. Off by default on servers | VS Code and T3 Code both offer this setting |

### Permission prompts while the client is offline

ACP says the agent [must not treat an ended connection as approval](https://agentclientprotocol.com/protocol/v2/tool-calls#requesting-permission). It also says an intermediary should not answer for the user [except under user-configured policy](https://agentclientprotocol.com/protocol/v2/security). I found no protocol timeout for a permission request in the tool-calls page.

Because the daemon stays connected to the agent, a pending request simply waits. Offer three policies per session:

1. **Wait for me** (default).
2. **Deny and continue:** refuse anything that would prompt, so the agent works around it. Claude Code has [`denyInsteadOfPrompting`](https://code.claude.com/docs/en/desktop-ssh#reduce-permission-prompts-and-questions) for the same purpose.
3. **Allow by rule:** the agent's own allow-list or automatic mode.

Never approve because time ran out. **[Inference]** Without a phone client, the user learns about a waiting prompt only on reopening the app. A single optional webhook per server is the cheapest fix, and could follow v1.

### Service management

- **Linux:** systemd user service. It needs [lingering](https://www.freedesktop.org/software/systemd/man/latest/loginctl.html) to run after logout. Enabling it may need `sudo`, so the setup flow must handle refusal.
- **macOS:** LaunchAgent. T3 Code's docs say to [stay logged in and lock the screen](https://github.com/pingdotgg/t3code/blob/7a6d7015ab560d122a567ca6b53b49a93483e0ce/docs/user/background-service.md).
- **Do not run as root.** On a VPS, prefer a dedicated user.
- **After a reboot,** mark interrupted sessions as "Interrupted". Offer to resume through ACP `session/load` or `session/resume` if the agent supports it. Do not restart work automatically.

### Updates and version skew

- Send a protocol version in the first message. **Same major version means compatible.** Emdash uses this rule and returns a typed "upgrade client" or "upgrade server" result.
- Install versions side by side and switch a `current` link atomically. Verify the checksum first. Keep the previous version for rollback, with a database snapshot if the schema changes.
- **Updating stops agents,** because they are children of the daemon. Default to "Update when idle", and show the count: "Restarting interrupts 2 running sessions".
- **Never downgrade automatically.** With two client machines on different versions, the older one must not replace a newer server.
- **[Inference] Later improvement:** move process ownership into a tiny supervisor that rarely changes, as Paradev does with its terminal daemon. Then the main daemon can update without stopping agents. Keep that boundary clean in v1, but do not build it yet.

### Multiple clients

Let several clients attach to one daemon from the start, such as a laptop and a desktop. Events go to all. The first permission answer wins, and others see who answered. **[Inference]** This costs little when the daemon numbers all events, and is hard to add later.

## 4. Credentials and security

### Rule: whatever an unattended agent needs must live on the server

Claude Desktop shows what happens otherwise. Its docs warn that with SSH sessions, [a task waits or stops when the forwarded sign-in expires](https://code.claude.com/docs/en/desktop-ssh#keep-a-task-running-overnight). Connector calls usually go through Desktop and can fail while it is disconnected.

| Credential | Where it lives | How it gets there |
| --- | --- | --- |
| **Claude subscription** | Server: `~/.claude/.credentials.json`, mode 0600 | Open a terminal in the ADE on that server and run Anthropic's own login. The user [pastes back a code](https://code.claude.com/docs/en/authentication#log-in-to-claude-code) |
| **Claude long-lived token** | Server secret file, passed as `CLAUDE_CODE_OAUTH_TOKEN` | [`claude setup-token`](https://code.claude.com/docs/en/authentication#generate-a-long-lived-token) lasts one year. It cannot fetch claude.ai connectors |
| **ChatGPT subscription (Codex)** | Server: `~/.codex/auth.json` | [`codex login --device-auth`](https://learn.chatgpt.com/docs/auth) on each server. Device login must be enabled in ChatGPT security settings |
| **API keys** | Server secret file, mode 0600 | Entered in the ADE and sent over SSH standard input, never as a command argument |
| **Git** | Server | Per-server key or token. See below |
| **MCP servers used by agents** | Server | Configure in the agent. [`claude mcp login --no-browser`](https://code.claude.com/docs/en/mcp) prints a URL and accepts the pasted redirect |
| **Tokens for the ADE's own screens** (issue lists, PR status) | Client keychain | Never sent to the server |

**Do not copy login files between machines.** OpenAI's guide says not to [share one `auth.json` across multiple machines](https://learn.chatgpt.com/docs/auth/ci-cd-auth), because one machine's refresh can invalidate the other's copy.

**Do not build a Claude login screen.** Anthropic [does not permit third-party developers to offer Claude.ai login](https://code.claude.com/docs/en/legal-and-compliance#authentication-and-credential-use) or to collect, store, or pass on those credentials. The same page allows a user to sign in to the unmodified Claude Code program. Opening a terminal for that program is therefore the safe design. A help-centre page dated 30 October 2026 says Agent SDK and third-party app use [still draws from plan limits](https://support.claude.com/en/articles/15036540-use-the-claude-plan-usage-limits). This policy changed several times in 2026, so check it again before release.

ACP supports this flow. An agent can advertise a [`terminal` login method](https://agentclientprotocol.com/protocol/v2/authentication#authentication-method-types), and clients can [query sign-in status](https://agentclientprotocol.com/announcements/auth-status-stabilized) before creating a session. The Codex adapter has a [`NO_BROWSER` setting](https://github.com/agentclientprotocol/codex-acp/blob/main/README.md) for remote machines.

### Git

- **Default:** a separate credential per server, so you can revoke one machine. A fine-grained token over HTTPS or `gh auth login` covers several repositories.
- **Deploy keys** are the tightest choice, but each is [limited to one repository and has no expiry](https://docs.github.com/en/authentication/connecting-to-github-with-ssh/managing-deploy-keys).
- **Avoid SSH agent forwarding.** The manual says to [enable it with caution](https://man.openbsd.org/ssh_config), because others who can reach the socket can use your keys. It also fails when you disconnect.

### Proxying MCP from the client

ACP has a [draft for tools supplied over the ACP connection](https://agentclientprotocol.com/rfds/mcp-over-acp). It would let secrets stay on the client. **[Inference]** Skip it in v1: such tools stop when the laptop closes. Add it later only for tools that need the desktop, and label them "needs this computer".

### Threat model

| Threat | Protection | What remains |
| --- | --- | --- |
| Someone on the network | SSH; the daemon opens no port | SSH itself: use keys only |
| Another user on the server | Socket mode 0600 plus a check of the peer's user ID | Root can read everything |
| Another program on the client | Forwarded socket in a private folder, mode 0600 | Programs running as you |
| Stolen laptop | Remove its SSH key from each server | Any cached transcripts on it |
| **Compromised server** | Separate credentials per server; nothing reusable sent from the client | That server's agent logins, repositories, and tokens are exposed |
| **Hostile server attacking the client** | Treat all server text as untrusted: [no raw HTML, no automatic links or commands](https://agentclientprotocol.com/protocol/v2/security) | Mistakes by the user |
| **Agent bypassing its own permission prompts** | Dedicated user; later, containers or a separate user per agent | See the next paragraph |

**[Inference] The least obvious risk:** an agent runs as the same operating-system user as the daemon. It can therefore reach the daemon's socket and read files that daemon can read. A malicious agent could approve its own request. Permission prompts protect against mistakes, not a hostile process. ACP agrees that a client [cannot prevent a malicious agent from acting](https://agentclientprotocol.com/protocol/v2/security). The practical boundary is the machine or user account. Say this in the interface when someone adds a server that holds other important data.

## 5. UX

### Add-server flow

1. **Host.** One field that accepts an alias, `user@host`, or an `ssh` command. Suggest hosts from `~/.ssh/config`. Optional name and colour.
2. **Verify identity.** First connection only: show the fingerprint and the command to check it.
3. **Sign in,** only if SSH asks for a password, passphrase, or code.
4. **Check the machine.** Platform, disk, `git`, `curl`, existing daemon, and agents found.
5. **Review and install.** Say exactly what will be added and where. One button.
6. **Agents.** Show each as Ready, Needs sign-in, or Not installed.
7. **Done.** Offer "Clone a repository" or "Start a session".

Show steps 4 and 5 as a live checklist, not a spinner. Keep the log one click away. Running setup again must repair, not duplicate; Paradev's `hosts add` [works this way](https://github.com/superset-sh/superset/blob/e5e4d9a1661d3332a766e542e892797e5368b5b9/apps/docs/content/docs/cli/cli-reference.mdx).

### Server states

| State | Meaning | Main action |
| --- | --- | --- |
| **Ready** | Link and daemon both healthy | New session |
| **Connecting** | First attempt under way | Cancel |
| **Reconnecting** | Link lost; retrying. Sessions may still run | Retry now |
| **Offline** | Retries exhausted, or machine asleep | Retry |
| **Disconnected** | The user chose this. No automatic retry | Connect |
| **Sign-in needed** | SSH needs a password or code | Sign in |
| **Host key changed** | Possible interception, or a reinstalled machine | Show details |
| **Setup incomplete** | Reachable; daemon missing or damaged | Repair |
| **Server stopped** | SSH works; daemon does not answer | Start |
| **Update available** | Compatible, but older | Update when idle |
| **Server too old** | Incompatible | Update and connect |
| **App too old** | Server is newer than this app | Update app |
| **Under pressure** | Ready, but low on disk or memory | View usage |

**Never present old information as current.** When a server is unreachable, show "Was running 6 min ago", not "Running". Keep cached transcripts readable, and keep the prompt draft. Do not queue prompts for later delivery in v1: a prompt that arrives hours late can do harm.

### Choosing where a session runs

- Put a **Runs on** control in the new-session composer beside project and agent. Default to the last server used for that project.
- Treat a **project** as one Git repository with a checkout on each server. If the chosen server has no checkout, offer "Clone here".
- Disable servers that cannot run the chosen agent, and say why: "Codex needs sign-in".
- Show the server's name and colour on every session row, terminal, and forwarded port. Running a command on the wrong machine is the mistake to design against.
- Do not balance load automatically. T3 Code offers it; one person with a few machines can choose.

### Moving a session

Do not promise a true migration. A session is bound to its machine, working directory, and agent. Claude Code stores transcripts [by working-directory path, in a format that changes between versions](https://code.claude.com/docs/en/sessions#where-transcripts-are-stored).

Two products show a workable design:

- **Codex** [hands off the chat and Git state](https://learn.chatgpt.com/docs/remote-connections), needs the same repository saved on both hosts, and interrupts a running chat.
- **T3 Code** [continues the thread elsewhere](https://github.com/pingdotgg/t3code/blob/7a6d7015ab560d122a567ca6b53b49a93483e0ce/docs/user/remote-access.md#continue-a-thread-on-another-machine). The original becomes read-only. Unpushed commits, edits, and new files travel; ignored files stay behind.

**[Inference] Recommended design, after v1:** "Continue on another server". Require an idle session. Send Git changes, start a new session with a summary and recent messages, and link both. Make the original read-only. List what stays behind: ignored files, `.env`, terminals, and running processes. For v1, pushing a branch and starting a new session covers the need.

## 6. v1 scope

**Build first**

1. Daemon with a local Unix socket. Use it for the local machine too, so there is one code path.
2. Event log, snapshot, replay, and command IDs. Test by killing the link in the middle of a turn.
3. SSH transport with one reconnect controller.
4. Install, repair, start, stop, and update over SSH for Linux (x64 and arm64) and Apple silicon.
5. Permission inbox, worktrees, terminals, diffs, and manual port forwarding.
6. Metrics, server settings, and removal.

**Later, in this order:** webhook notification, continue on another server, browser or phone client through Tailscale Serve, separate process supervisor, containers.

**Questions to settle with a prototype**

- Does a small ADE protocol stay smaller than adopting AHP?
- Which ACP agents recover a session cleanly after the daemon restarts?
- How much event data does a long session produce, and when should old tool output be dropped? T3 Code [had to add clean-up and repair tools](https://github.com/pingdotgg/t3code/blob/7a6d7015ab560d122a567ca6b53b49a93483e0ce/docs/user/background-service.md#reclaim-database-space).

## 7. Screens and states to mock up

Example data uses invented hosts and reserved addresses.

### Shared example data

| Name | SSH target | System | Agents | State |
| --- | --- | --- | --- | --- |
| This Mac | local | macOS, Apple silicon, 32 GB | Claude Code, Codex, OpenCode | Ready |
| hetzner-1 | `ade@203.0.113.24` | Ubuntu 24.04, 8 vCPU, 16 GB | Claude Code, Codex | Ready, 3 sessions |
| mac-mini | `mac-mini` (via Tailscale) | macOS, Apple silicon, 24 GB | Claude Code; Codex needs sign-in | Reconnecting |
| homelab | `ssh -p 2222 dev@homelab.local` | Debian 13, 4 cores, 32 GB | OpenCode | Offline, last seen 2 h ago |

### Screens

1. **Server list** (Settings > Servers, and a compact version in the sidebar)
   - Row: colour, name, target, state, sessions running, sessions waiting for you, CPU, memory, disk free, version.
   - Example: `hetzner-1 · Ready · 3 running · 1 needs you · CPU 41% · 9.2 of 16 GB · 61 GB free · 0.4.2`
   - States: only the local machine (first run); mixed; one reconnecting; all remote servers offline.

2. **Add server: host**
   - Field `Host or SSH command`, value `ssh -p 2222 dev@homelab.local`. Suggestions from SSH config: `hetzner-1`, `mac-mini`.
   - Fields `Name` and `Colour`. Help link: "Machine behind a home router? Use Tailscale."
   - States: empty; suggestions open; invalid input; `ssh` not found; host already added.

3. **Add server: verify identity**
   - "First connection to 203.0.113.24. ED25519 fingerprint `SHA256:Jx3v...9QkE`."
   - Command to copy: `ssh-keygen -lf /etc/ssh/ssh_host_ed25519_key.pub`. Buttons: `Trust and connect`, `Cancel`.
   - Variant: **key changed**. Blocking, no bypass, with old and new fingerprints.

4. **SSH sign-in prompt**
   - Variants: key passphrase, password, one-time code. State: wrong password, try again.

5. **Add server: check and install** (live checklist)
   - `Connected as ade` · `Ubuntu 24.04, x64` · `61 GB free` · `git 2.43` · `Installing ADE server 0.4.2 (38 MB)` · `Starting service` · `Checking connection`
   - Before starting: "Adds `~/.ade` and a user service named `ade-server`. Opens no network ports."
   - Failures: unsupported platform; no internet on the host (offer to copy from this Mac); no space; `curl` missing; lingering needs `sudo` (show the command); newer server already installed; socket forwarding disabled.

6. **Add server: agents**
   - `Claude Code 2.1.350 · Signed in` · `Codex 0.98 · Needs sign-in · [Sign in]` · `OpenCode · Not installed · [Install]`
   - Sign-in opens a terminal labelled `hetzner-1`, with the link and one-time code easy to copy. States: waiting, signed in, code expired.

7. **Server detail**
   - **Overview:** state, uptime 12 d 4 h, latency 38 ms, version, usage charts, sessions by memory.
   - **Agents:** version, account type, sign-in end date where known.
   - **Projects:** repository, path, worktrees, disk used.
   - **Git access:** test result per repository, such as `Can fetch; cannot push`.
   - **Settings:** worktree folder `~/ade/worktrees`, maximum running sessions 4, keep awake, connect at launch.
   - **Logs**, and **Remove server**.

8. **New session, with Runs on open**
   - Project `acme-api`, branch `main`, agent `Claude Code`, workspace `New worktree`, permissions `Ask before commands`, when away `Wait for me`.
   - Options: `hetzner-1 · 9.2 of 16 GB`; `mac-mini · Reconnecting` (disabled); `homelab · No Claude Code` (disabled); `This Mac`.
   - Variant: repository missing. "acme-api is not on hetzner-1. Clone to `~/code/acme-api`?" States: cloning, access denied.

9. **Session view for a remote session**
   - Header: `hetzner-1` with colour, worktree `~/ade/worktrees/acme-api/fix-login`, branch, link state.
   - States: live; reconnecting ("Showing messages up to 14:02. The agent may still be working."); catching up ("Loading 84 new events"); caught up, with a "While you were away" divider; offline and read-only, draft kept; interrupted by a restart, with `Resume`; agent crashed, with the last error lines.

10. **Permission inbox across servers**
    - `hetzner-1 · acme-api · fix-login · Claude Code wants to run: pnpm db:migrate · waiting 47 min · Allow once / Deny`
    - States: none; several servers; answered on another device; server unreachable, so it cannot be answered now.

11. **Ports**
    - `hetzner-1 :3000 → localhost:3000 · Vite · Open`
    - States: detected but not forwarded; forwarded; local port busy (`:3000 → localhost:54321`); process stopped.

12. **Update server**
    - "hetzner-1 runs 0.4.2. Version 0.5.0 is available. 2 sessions are running." Buttons: `Update when idle`, `Update now and interrupt 2 sessions`.
    - States: scheduled, updating, failed and restored to 0.4.2, server too old, app too old.

13. **Remove server**
    - `Forget on this Mac` keeps everything on the server. `Uninstall from server` stops the daemon and removes the service.
    - Warn: "2 worktrees have uncommitted changes. They will be kept."

14. **Continue on another server** (design now, build later)
    - From `mac-mini` to `hetzner-1`. Travels: 3 unpushed commits, 5 changed files, summary, last 20 messages. Stays: `.env`, `node_modules`, 1 terminal.
    - States: must be idle; missing repository; branch conflict; done, with links both ways.

**Mock up first:** 1, 5, 8, 9, and 10. They carry the unusual states: partial setup, wrong machine, stale information, and prompts waiting while you were away.

## What I could not verify

- **Runtime behaviour.** Everything here is from documents and source. I did not test reconnection, installation, or agent recovery.
- **Zed agents after disconnect.** The source shows a 10-minute server timeout and client-launched agents. I did not trace or test when the agent process dies.
- **Which ACP agents** support `session/load` or `session/resume` well. Check each adapter.
- **AHP gaps.** I searched its specification folder for metrics and worktree channels, not every schema file.
- **OpenCode** workspace isolation, and most of its long server API page.
- **JetBrains** backend lifetime after disconnect, and Gateway's current status.
- **Cloudflare Tunnel** decryption at the edge. I did not find the exact statement in the pages I read. Its FAQ is reported by search to confirm WebSocket support.
- **Ona's** acquisition: whether it has closed. A competitor's page claims Ona Cloud shut down in October 2026. I found no confirmation.
- **Conductor:** search results showed banners about joining Meta. I did not confirm this.
- **Omnara, Daytona, and Sculptor:** limited to search results or partial pages. The Omnara and Daytona pages I tried returned "not found".
- **Cursor:** the page I read does not state session limits per machine.
- **Paradev** relay encryption: I found no end-to-end encryption claim in the documents I searched.

## Sources and versions

Source code read at these commits, on 31 December 2026:

| Project | Commit | Commit date |
| --- | --- | --- |
| [agentclientprotocol/agent-client-protocol](https://github.com/agentclientprotocol/agent-client-protocol/tree/be49d122f2aaa7f9bc979063f1415aed3229ea79) | `be49d12` | 2026-12-31 |
| [agentclientprotocol/rust-sdk](https://github.com/agentclientprotocol/rust-sdk/tree/63567678cabe3cc3e1a70667aca8f74ce1b7d9ac) | `6356767` | 2026-12-31 |
| [microsoft/agent-host-protocol](https://github.com/microsoft/agent-host-protocol/tree/47e5e83367002182b13cbd5acb6587790edda77a) | `47e5e83` | 2026-12-14 |
| [generalaction/emdash](https://github.com/generalaction/emdash/tree/847cd505147b9586a318df1698ad6ea233186f96) | `847cd50` | 2026-12-30 |
| [pingdotgg/t3code](https://github.com/pingdotgg/t3code/tree/7a6d7015ab560d122a567ca6b53b49a93483e0ce) | `7a6d701` | 2026-12-31 |
| [superset-sh/superset (Paradev)](https://github.com/superset-sh/superset/tree/e5e4d9a1661d3332a766e542e892797e5368b5b9) | `e5e4d9a` | 2026-12-30 |
| [openai/codex](https://github.com/openai/codex/tree/cfbdbdcc4a6308425c91e70d30fca332f1bdd530) | `cfbdbdc` | 2026-12-28 |
| [anomalyco/opencode](https://github.com/anomalyco/opencode/tree/a90d7121ba3a903317386641cd76447a3810ca51) | `a90d712` | 2026-12-31 |
| [zed-industries/zed](https://github.com/zed-industries/zed/tree/a83ce67129ca2ba66addf5f5707cd2aa775f9f5b) | `a83ce67` | 2026-12-29 |
| [slopus/happy](https://github.com/slopus/happy/tree/95790303de063fdc77868914b0ed2f29f911c15c) | `9579030` | 2026-12-31 |

These are main-branch commits, not release tags, so shipped versions may differ.

**Read these first**

1. [Emdash: Workspace Server architecture](https://github.com/generalaction/emdash/blob/847cd505147b9586a318df1698ad6ea233186f96/agents/architecture/workspace-server.md). The same design, already built: install, recovery, and version rules.
2. [AHP and ACP](https://microsoft.github.io/agent-host-protocol/guide/ahp-and-acp). Why a second protocol belongs above ACP.
3. [Claude Desktop: Leave a task running](https://code.claude.com/docs/en/desktop-ssh#leave-a-task-running). What breaks when credentials stay on the laptop.
