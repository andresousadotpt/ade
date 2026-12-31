# Agents

ADE talks to agents over the [Agent Client Protocol](https://agentclientprotocol.com) (ACP). Some agents speak it themselves. Claude and Codex need an adapter, and this folder pins the version of each one.

| Adapter | Version | Licence |
| --- | --- | --- |
| `@agentclientprotocol/claude-agent-acp` | 0.120.1 | Apache-2.0 |
| `@agentclientprotocol/codex-acp` | 2.18.0 | Apache-2.0 |

The Claude adapter downloads Claude Code from Anthropic, which has its own terms, not an open source licence. Nothing from these packages is part of this repository.

## Install

You need Node.js 22 or later. In this folder, run:

```sh
npm ci --ignore-scripts
```

This installs exactly what the lockfile says, about 800 MB. `--ignore-scripts` stops packages from running their own code during the installation. The `.npmrc` file here sets the same option, in case you forget it.

## Write the agents file

The server starts only the agents in a file that you write:

```sh
ade-daemon --port 7421 --data <folder> --agents <file>
```

The desktop app takes the path of the file from `ADE_AGENTS`.

```json
{
  "claude": {
    "name": "Claude",
    "command": "node",
    "args": ["/path/to/ade/agents/node_modules/@agentclientprotocol/claude-agent-acp/dist/index.js"],
    "askMode": "default"
  },
  "codex": {
    "name": "Codex",
    "command": "node",
    "args": ["/path/to/ade/agents/node_modules/@agentclientprotocol/codex-acp/dist/index.js"],
    "askMode": "read-only"
  },
  "opencode": {
    "name": "OpenCode",
    "command": "opencode",
    "args": ["acp"]
  }
}
```

| Field | Meaning |
| --- | --- |
| `name` | How the app calls the agent |
| `command`, `args` | The program and its arguments. No shell is used, so `~` and `$HOME` don't work |
| `askMode` | The id of the agent's mode that asks for approval. Optional |

Use full paths. An app that starts from the Dock may not find `node` or `opencode` by name.

## When each agent asks

ADE sets `askMode` before every message, and sends nothing if the agent doesn't accept it.

- **Claude, `default`:** asks before it changes files and before it runs most commands.
- **Codex, `read-only`:** asks before it edits files or uses the internet. Commands that only read can run without asking. In its other modes, Codex can change files in the project without asking.
- **OpenCode, no `askMode`:** its modes are kinds of agents, such as `build` and `plan`. None of them turns approvals on. **By default, OpenCode runs commands and changes files without asking.** It asks only before it reads `.env` files. ADE shows a notice in the first turn of each session.

To make OpenCode ask, add rules to its own settings in `opencode.jsonc`. See its [permissions page](https://opencode.ai/docs/permissions/).

```jsonc
{
  "$schema": "https://opencode.ai/config.json",
  "permissions": [
    { "action": "shell", "resource": "*", "effect": "ask" },
    { "action": "edit", "resource": "*", "effect": "ask" },
    { "action": "external_directory", "resource": "*", "effect": "ask" }
  ]
}
```

## Signing in

ADE offers the ways to sign in that the agent itself describes. It never reads or saves your login: the agent keeps it where it always does, and other programs that use the same agent share it. **If you sign out in ADE, you may be signed out there too.**

- The login runs on the computer that runs the agent. A page that returns to `localhost` can't finish from another computer. Use a device code if the agent offers one.
- Before a login runs in a terminal, ADE shows the whole command. That includes the `args` from your agents file, so don't put keys there.
- ADE refuses a login that sets variables such as `PATH`, `NODE_OPTIONS` or `HTTPS_PROXY`. If you need a proxy, set it for the server.

## What ADE can't promise

- **Rules saved in an agent's own settings still apply.** If you allowed a command there, or chose "don't ask again", the agent runs it without asking ADE.
- **An agent has the same rights as your user account.** It can read and change everything that you can. An approval is a request from the agent, not a wall around it.

## Update

1. Change the version in `package.json`, then run `npm install --ignore-scripts`.
2. Check the licence, the modes and the names of the messages in the new version.
3. Run the server's tests, then try the agent by hand in an empty folder.
