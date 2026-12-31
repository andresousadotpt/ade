# Environment variables and secrets: type once, use on the machines you choose

Research date: 31 December 2026. Scope: one user, 2 to 5 machines, one daemon on each, joined by Tailscale.

**How to read this.** Linked statements come from the linked source. **[Inference]** marks my own reasoning. Nothing was built. I ran one small test, described in section 2. Gaps are in [Not verified](#not-verified).

## Summary

**Recommendation: build only our own environment variables first, in an encrypted store. An agent asks for a secret by name, you type it in the app, and the daemon gives it only to commands you approve. The agent learns the name, never the value.**

1. **The agent asks** with a tool, `request_secret`: name, reason, and where it will be used.
2. **You type the value** in the app. It is encrypted for the machines you choose and saved as a variable.
3. **The agent hears** "STRIPE_TEST_KEY is available" or "declined".
4. **The daemon runs the command**, not the agent. It adds the value to that one command and removes it from the output.

**Verdict on "never shares the value with the agent".** The ADE can keep that promise for itself: it never sends the value to the agent. It can't promise that the agent never gets it. Agents write the code that your approved command runs, and that code can print or send the value.

One design comes close to the full promise: **a local proxy that adds the key to web requests, with the key held by a separate system user**. The key then never enters any program the agent controls. It works for web services such as Stripe, not for a database address or most dev servers. Build it second.

| Sentence | True? |
| --- | --- |
| "The agent can never see it" | **No.** Don't write this |
| "The ADE doesn't show this value to agents. Commands you approve can use it, and code they run could reveal it." | **Yes, in version one** |
| "Agents can use this key with api.stripe.com. They don't get the key itself." | Yes, with the proxy and a separate system user |

**Report 18 is partly wrong.** "Never copy" is right for sign-ins that change when used. It is wrong for ordinary secrets such as `DATABASE_URL`. See section 4.

**Password managers are not part of this feature.** They are ordinary marketplace apps, like Linear. Values that an agent fetches through them are visible to it. See section 5.

**The best protection is not software.** Give agents test keys with few rights. Keep production keys out.

## 1. The model

**Two types.** A **variable** is readable, such as `LOG_LEVEL`. A **secret** can be replaced but not shown again. Vercel makes the same split: its Secret values are [write-only after saving](https://vercel.com/docs/environment-variables/sensitive-environment-variables).

**Three levels.** The most specific one wins, as in [GitHub Actions](https://docs.github.com/en/actions/reference/security/secrets):

1. One project and one environment, such as `shop / staging`
2. One project
3. All projects

**Machines are a separate question.** A list says which machines may hold the value. One machine may have its own value, because a database address often differs. That value beats all three levels.

**"This session only"** is a tick box, not a level. Leave out rules per agent: all agents on a machine run as the same user, so such a rule would promise too much **[Inference]**.

**Real variables beat `.env` files in some tools.** In Vite, variables that already exist [have the highest priority](https://vite.dev/guide/env-and-mode). Show the user when a project's `.env` has the same name.

### What others do

| Tool | Idea worth taking |
| --- | --- |
| **GitHub Codespaces** | You choose [which repositories](https://docs.github.com/en/codespaces/managing-your-codespaces/managing-your-account-specific-secrets-for-github-codespaces) get each secret |
| **Devin** | The agent asks on a card. The value [counts for this session unless you save it](https://docs.devin.ai/product-guides/secrets) |
| **Cursor** (docs now under Grok Build) | Four types. "Runtime secrets" are [removed from tool results, chat and commits](https://docs.grok.com/build/agents-window/cloud-agent/security-network), but are still in the environment |
| **T3 Code** | Honest labels: ["Hidden from agent" or "Agent access for 24h"](https://github.com/pingdotgg/t3code/blob/ed10b5a8a5ada491c7e4f209f5fb0921a3abb6b8/packages/client-runtime/src/secretRequest.ts#L31). For shell commands it [writes a file that the agent can read](https://github.com/pingdotgg/t3code/blob/ed10b5a8a5ada491c7e4f209f5fb0921a3abb6b8/docs/user/secrets.md) |
| **fnox** (MIT, Rust) | **Closest match.** Its [`request_secret`](https://github.com/jdx/fnox/blob/main/docs/guide/mcp.md) opens a local page for you, and `exec` runs a command and hides the values. It has no store shared between machines and no approval in an app |
| **OpenCode** | Had an `env_secrets` experiment and [removed it](https://github.com/anomalyco/opencode/blob/4b7c2b0249e00b519f6c1617deba173aa4799cdb/packages/core/src/env-secret/sql.ts). I found no reason |
| **Doppler** | A server token is [read-only for one project and environment](https://docs.doppler.com/docs/service-tokens) |
| **direnv** | A new file from a repository [does nothing until you allow it](https://direnv.net/man/direnv.1.html) |
| **dotenvx, SOPS** | Encrypted values [live in Git](https://github.com/dotenvx/dotenvx), and SOPS [can use age](https://github.com/getsops/sops). Good for teams. For one person the machine list is simpler |

## 2. What "never shares the value" can mean

### The same user can look

If agent and command run as the same Unix user, the agent can read the command's environment while it runs.

- **Linux.** Reading `/proc/<pid>/environ` needs only a [read-type check](https://man7.org/linux/man-pages/man5/proc_pid_environ.5.html). The common protection called Yama [covers only the stronger attach-type checks](https://man7.org/linux/man-pages/man2/ptrace.2.html).
- **macOS.** The kernel refuses other users, and [hides the variables of "restricted" programs](https://github.com/apple-oss-distributions/xnu/blob/main/bsd/kern/kern_sysctl.c), such as Apple's own. Others are open.
- **My test** on macOS 26.5.1 with dummy values: a separate process read the variable of a running Node process. It could not read the one of `/bin/sleep`. So `pnpm dev` is readable.

The agent can also read files and call programs that the daemon's user can. Hiding a value in the interface changes none of this.

### Seven designs compared

"Leaks" are ways that remain. All rows also remove known values from output. The ratings are **[Inference]** from the facts above.

| Design | Stops | Still leaks | Cost |
| --- | --- | --- | --- |
| **1. In the agent's environment, or a `.env` file** | Only the chat copy | Everything | None |
| **2. The daemon runs the exact command you approved** | Value in the agent's context, a simple `printenv` | Reading the process, encoded output, files the command writes, changed project code, network | One card per new command |
| **3. As 2, under a separate system user** that also owns the store | Also reading the process, its memory and the store | Whatever the command's code prints, writes or sends | Admin password once. File permissions. Poor fit for Xcode and simulators |
| **4. As 3, from a clean copy of a commit you approved** | Also code changed after approval | Whatever that commit and its packages do | Useless while coding. Good for "deploy" or "migrate" |
| **5. The agent in a sandbox or container** | Reading other processes, hidden files, unknown hosts | Data sent to allowed hosts | Trouble with Docker, Xcode and databases |
| **6. Proxy adds the key, same user** | Value in the environment, output, files and code | The agent can read the store or the proxy | Web requests only. Tools must trust a local certificate |
| **7. Proxy and store under a separate user** | **The agent getting the value** | Misuse: the agent can do whatever the key allows. A service that repeats the key in its answer | As 6, plus the admin password |

Three points matter:

- **Pinning a script by its fingerprint is weak while coding.** `pnpm test` loads test files that the agent just wrote. You would have to pin the whole project and its packages.
- **A proxy doesn't need a network block to protect the key.** A program that goes around it simply has no key. You need the block only to stop other data from leaving **[Inference]**.
- **A sandbox does help with design 2.** Codex's macOS rules let a command [inspect only processes in its own sandbox](https://github.com/openai/codex/blob/cfbdbdcc4a6308425c91e70d30fca332f1bdd530/codex-rs/sandboxing/src/seatbelt_base_policy.sbpl). But the ADE does not control every agent's sandbox.

fnox says the same about its version of design 2: it is ["**not** isolation: the agent chooses the command, and a command can encode or send a value somewhere"](https://github.com/jdx/fnox/blob/main/docs/guide/mcp.md).

### Who already uses a proxy

| Product | How | Limit |
| --- | --- | --- |
| **Cursor HTTP secrets** | Placeholder in the machine, [real key added outside it](https://docs.grok.com/build/agents-window/cloud-agent/http-secrets) for one host | Early access. **Not available on your own machines**, because their traffic doesn't pass the proxy |
| **Claude Code** | [`mask`](https://code.claude.com/docs/en/settings-reference#sandbox-credentials-envvars) gives sandboxed commands a placeholder | Needs its sandbox, which is ["not a security boundary"](https://code.claude.com/docs/en/sandboxing), and an experimental setting |
| **Codex** | [`credential_masking`](https://github.com/openai/codex/blob/cfbdbdcc4a6308425c91e70d30fca332f1bdd530/codex-rs/network-proxy/README.md) feature flag | You configure each service |
| **fnox** | [`fnox proxy run`](https://github.com/jdx/fnox/blob/main/docs/guide/proxy.md) with rules per host, method and path | Without its sandbox, a process of the same user [can go around it](https://github.com/jdx/fnox/blob/main/docs/guide/proxy.md#what-it-does-not-protect-against) |
| **Infisical Agent Vault** | Also covers [databases and SSH](https://infisical.com/docs/documentation/platform/agent-vault/databases-and-ssh) | Another service to run |
| **Docker, 1Password with OpenShell** | [Docker](https://docs.docker.com/ai/sandboxes/security/credentials/) and [OpenShell](https://www.1password.dev/environments/nvidia-openshell) add keys outside the sandbox | Needs that sandbox |

**So yes, an agent that runs as the daemon's user can bypass a proxy.** It reads the key from the store instead. Design 7 is the only one that closes this.

### What truly protects, and what only prevents accidents

| Truly protects | Only prevents accidents |
| --- | --- |
| Not giving the secret | Hiding it in the interface |
| A key with few rights. Stripe [recommends restricted keys](https://docs.stripe.com/keys/restricted-api-keys) for agents | Removing it from output and logs |
| A key that ends soon | Asking the agent not to print it |
| Design 7 | A name filter such as `*_KEY` |

## 3. Ways to deliver a secret

### What agents do with variables they inherit

| Agent | Default | Filter by name |
| --- | --- | --- |
| **Claude Code** | Commands see [secrets you exported](https://code.claude.com/docs/en/sandbox-setup#protect-credentials) | Off. [`CLAUDE_CODE_SUBPROCESS_ENV_SCRUB=1`](https://code.claude.com/docs/en/env-vars#what-the-subprocess-environment-scrub-removes) removes names and values that look like credentials, but keeps GitHub tokens |
| **Codex** | Commands inherit everything | A `KEY`, `SECRET`, `TOKEN` filter exists but is [off by default](https://github.com/openai/codex/blob/cfbdbdcc4a6308425c91e70d30fca332f1bdd530/codex-rs/config/src/shell_environment_policy.rs#L136). It misses `DATABASE_URL` |
| **OpenCode** | Commands get [the process environment](https://github.com/anomalyco/opencode/blob/4b7c2b0249e00b519f6c1617deba173aa4799cdb/packages/core/src/shell.ts#L960) | None in the code I read |

**Rule: start every agent with a clean, listed environment.** Don't pass on the daemon's own. The one exception is the agent's own sign-in.

### The five ways

| Way | Safety | Dev server | Tests | Docker | Xcode |
| --- | --- | --- | --- | --- | --- |
| Agent's environment | Lowest | Yes | Yes | Yes | Yes |
| **Approved command through the daemon** | Middle | Yes, output shown by the daemon | Yes | Yes, but values can be read from the container | Yes, as your user |
| Written `.env` file | Low. Stays on disk, may be committed | Yes | Yes | Yes | Needs a script |
| **Local proxy** | Highest for web keys | Only if the tool uses proxies and trusts the certificate | Same | Extra setup | Rarely useful |
| **MCP gateway only** | High. The gateway makes the call ([report 02](02-connections.md)) | No | No | No | No |

The table is **[Inference]**. One known limit: [most database drivers ignore proxy settings](https://code.claude.com/docs/en/sandbox-reference#sandbox-network-proxy).

**Offer two ways in version one:** approved commands and the MCP gateway. Agents reach the first by a tool, `run_with_secrets`, or by typing `ade run -- pnpm dev`. Both only *ask* the daemon. The daemon starts the program.

**A `.env` file is an explicit export**, for tools that need one. Warn, check that Git ignores it, and delete it when the session ends. 1Password's version is a pipe that never stores the values, but Vite [may restart again and again](https://www.1password.dev/environments/local-env-file#limitations) because of it.

## 4. Storage and sharing between machines

### Where the line is

**Ask: does using it change it?**

| Kind | Example | Rule |
| --- | --- | --- |
| **Changes when used**, or belongs to one device | Claude, Codex, OAuth sign-ins, device keys | **Never copy.** Sign in on each machine. Report 18 is right |
| **Fixed, and one value for all** | `DATABASE_URL`, a webhook secret | **Copy, encrypted, to chosen machines** |
| **Fixed, but you can make many** | npm token, Stripe key | Copying is allowed. One per machine is better for servers, because you can cancel only the lost one |

Report 18 used the third row's argument to exclude the second row.

### How it works

It builds on report 18's signed items. The design is **[Inference]**.

- **Each daemon has its own encryption key**, separate from its signing key. The public half is in the signed machine list.
- **The app encrypts the value** for each chosen machine, for one trusted Mac, and for the recovery kit. Then your device signs it.
- **Every machine stores the sealed item**, so any machine can go missing. The name is sealed too. A machine that is not chosen sees that an item exists, its version and its size. It sees no name and no value.

| Event | What happens |
| --- | --- |
| **Add a machine** | You tick secrets for it. The trusted Mac opens and seals them again |
| **Remove a machine** | It gets no new versions. It still knows the old values |
| **Lose a machine** | A list: "3 secrets were on build-01. Replace them at the provider". Sealing again does not help |
| **Replace a value** | New version. Keep the previous one for 7 days, then delete it. Old backups still hold it |
| **Lose everything** | Backup file plus the 24 words bring back these secrets. Sign-ins stay lost |

### Library

**Use [`age`](https://crates.io/crates/age).** Version 0.13.0, 1 December 2026, MIT or Apache-2.0. One file can have several recipients, and the browser and phone can use the [TypeScript version](https://github.com/FiloSottile/typage). Two cautions: the project calls everything before 1.0 [a beta](https://github.com/str4d/rage/blob/main/age/CHANGELOG.md), and encryption does not prove who sent a value. Report 18's signature does that.

| Alternative | Why not first |
| --- | --- |
| [`hpke`](https://crates.io/crates/hpke) 0.15.3, December 2026, MIT or Apache-2.0 | Sound, but you would design your own file format |
| [`crypto_box`](https://crates.io/crates/crypto_box) | Last stable release is from 2023 |

### Where the private key lives

| Machine | Place | Protects against | Not against |
| --- | --- | --- | --- |
| **Mac** | Login Keychain. A Rust library [supports programs without a provisioning profile](https://github.com/open-source-cooperative/apple-native-keyring-store) | A stolen disk | A hostile program of your user, fully |
| **Mac, later** | Secure Enclave, as [age-plugin-se](https://github.com/remko/age-plugin-se) does | Copying the key elsewhere | Using it on this Mac |
| **Linux VPS** | [systemd credentials](https://www.freedesktop.org/software/systemd/man/latest/systemd-creds.html): encrypted with a TPM chip if present, else a key only root can read | A copied backup of the service files | Root, and the provider's staff |
| **Linux fallback** | A file with mode 0600 | Other users | The agent, which is the same user |

**At night the key must work without you.** So the daemon's key has no fingerprint check. Only *changes* need your approval. After a restart, a Mac's login Keychain opens when you log in, so night runs wait until then **[Inference]**.

**The keeper.** Put the store, the key, the proxy and the output filter in their own small program from the start. In version one it runs as your user. Later it moves to its own system user, which needs an admin password once. Do that **on the VPS first**. It must check your device's signature on each approval itself. Otherwise an agent could pretend to be the daemon and ask for anything.

## 5. Password managers are ordinary apps

Bitwarden or 1Password can be added from the marketplace, like Linear or Google Drive. The agent uses the app to fetch a value. **This is a different promise from sections 2 to 4: the agent receives what it fetches.**

| Official tool | Does the agent get values? | Can you limit it? |
| --- | --- | --- |
| [Bitwarden MCP server](https://github.com/bitwarden/mcp-server) | **Yes.** It reads passwords and notes, and warns that answers may reveal them | No limit found. It works on the unlocked vault |
| [Bitwarden Secrets Manager, `bws`](https://bitwarden.com/help/secrets-manager-cli/) | **Yes**, as command output | [One project, read only](https://bitwarden.com/help/machine-accounts/) |
| [1Password Environments MCP server](https://www.1password.dev/environments/mcp-server) | **Not in its answers**, only names. It can create a `.env` file, which [the agent can read](https://www.1password.dev/security-for-ai) | You approve each Environment |
| [1Password command line, `op`](https://www.1password.dev/cli/secrets-environment-variables) | **Yes**, if the agent reads an item | [Chosen vaults](https://www.1password.dev/service-accounts/get-started), with a service account |

**Show this when connecting:** "Values that an agent fetches with this app are visible to the agent and to its model provider."

Suggest a separate vault or project that holds only test keys, with read-only access. The ADE's output filter does not know these values, so it can't remove them. To keep a value away from the agent, save it as a variable instead.

## 6. The experience

### Asking: our own tool, not ACP's form

- **ACP forms are forbidden for this.** Form mode [must not be used to request secrets](https://agentclientprotocol.com/protocol/v1/elicitation). Its answer would also go to the agent.
- **Link mode is allowed** in ACP and [MCP](https://modelcontextprotocol.io/specification/2026-07-28/client/elicitation), but OpenCode does not support it in ACP ([report 07](07-chat-protocol.md)).
- **So use our own tool on the ADE's gateway.** The app draws the card itself. The gateway already knows which session calls, from its token.

**Return quickly.** A tool that waits for a person can time out: by default Claude Code limits [each HTTP request to 60 seconds](https://code.claude.com/docs/en/env-vars), and Codex [a tool call to 300](https://github.com/openai/codex/blob/cfbdbdcc4a6308425c91e70d30fca332f1bdd530/codex-rs/codex-mcp/src/rmcp_client.rs#L128). Answer `waiting` at once, then send "available" as a new message. **[Inference]**

```text
request_secret(name, reason, used_for)     -> waiting | available | declined
run_with_secrets(command, folder, names)   -> output with known values removed
list_secrets()                             -> names this project may use
```

**The value's path:** app → sealed for the target machine → that machine's keeper. It never enters the session, the event log or the chat. If your phone reaches build-01 through This Mac, This Mac forwards only sealed data.

| Situation | Behaviour |
| --- | --- |
| **Agent on another server** | The card names it: "Will be stored on build-01". The app seals the value for that machine |
| **Phone** | A notice says "An agent needs something from you", without the name. You type only inside the app. As in report 18, the page must come from a Mac, because a page from a hacked VPS could steal what you type |
| **Nobody watching** | A schedule lists its secrets and commands when you create it. If it asks for another one, the run ends as "Needs you" and can start again later. It never waits all night, and never gets a new command approved by itself |

**Rules for the request [Inference].** Mark the reason as "Claude Agent wrote this". Refuse names that change how programs start, such as `PATH`, `NODE_OPTIONS` or `LD_PRELOAD`: Bitwarden warns that some names [may allow code to run](https://bitwarden.com/help/secrets-manager-cli/). Limit to 3 requests per session, then ask you first.

### Creating and pasting

- **In the terminal:** `ade secret set NAME` asks with hidden input. It never accepts the value as an argument, so it can't land in shell history.
- **A whole `.env`:** a table with name, type guess and a tick. Values stay hidden. Offer to delete the file afterwards.
- **Clipboard history:** the app can't stop another app from saving what you copied. When it copies a value itself, mark it as [concealed](http://nspasteboard.org/), a convention that some clipboard tools follow.
- **A secret in a chat message:** check before sending. Offer **Save as secret**, which puts only the name in the message, and **Send as it is**. T3 Code does this and says [detection can miss keys](https://github.com/pingdotgg/t3code/blob/ed10b5a8a5ada491c7e4f209f5fb0921a3abb6b8/docs/user/secrets.md). [Kingfisher](https://github.com/mongodb/kingfisher) (Rust, Apache-2.0) has ready-made rules.

### Removing values from what is shown

**[Inference]** The keeper compares output with known values, and with their Base64, URL and hex forms, before anything is stored or sent.

| Place | Works | Fails when |
| --- | --- | --- |
| Command output, chat | Usually | The value is split, reversed, compressed or encrypted. GitHub says its own removal is ["not guaranteed"](https://docs.github.com/en/actions/concepts/security/secrets) |
| Short values | No | Removing "admin" would damage normal text. Skip values under 8 characters. Vercel [starts at 32](https://vercel.com/docs/environment-variables/sensitive-environment-variables#build-log-redaction) |
| Changes view | The view only | The file still holds the value. Show an alert, not a mask |
| Your own terminal | No | It is your terminal |
| Screenshots, recordings | No | The value is in a picture ([report 13](13-computer-use-experience.md)) |
| Phone notices | Yes | Never include command output |

**Last use** shows machine, command, session and time. It counts only uses through the ADE.

## 7. Danger cases

The answers are **[Inference]**, unless linked.

| Case | Answer | What remains |
| --- | --- | --- |
| **Production secrets** | Not offered to agents. A production value needs a clean copy of an approved commit (design 4) and your approval each time | You can still paste one under a test name. Warn on `sk_live_` |
| **Schedules** | Only listed secrets, only saved commands. Changing either needs approval | Project code may have changed since |
| **Hacked VPS** | It has only its own values. Lost-machine list tells you what to replace | It keeps and uses them until you do |
| **Hidden instructions in an issue** | The agent can only ask. Each new command needs a card | A harmless-looking `pnpm test` with changed tests. Test keys limit the damage |
| **A repository that asks by name** | A project file may list names. Nothing is matched until you allow it for this project | You may allow too much |
| **An agent commits a secret** | Compare each commit and push with known values and with Kingfisher's rules | The agent can call `git` itself. Turn on [GitHub's push protection](https://docs.github.com/en/code-security/concepts/secret-security/push-protection) too |
| **The agent approves its own command** | Approvals need your device's signature ([report 18](18-shared-configuration.md)) | Until that exists, a hostile agent on the same Mac can cheat |

## 8. Smallest first version

| Step | Build | Done when |
| --- | --- | --- |
| 1 | Keeper program with sealed store, on one Mac. Variables and secrets, projects and environments. Clean environment for agents | An agent's `printenv` shows no secret |
| 2 | **`request_secret` and its card** | A search of database, logs and chat finds no trace of a test value |
| 3 | **`run_with_secrets`, `ade run`, approval card, output filter** | Plain, Base64, URL and split-over-two-writes forms are removed |
| 4 | `.env` import, chat warning, commit check | |
| 5 | Second machine: choose machines, replace, lost-machine list. Phone card | A machine that is not chosen can't show the name |
| 6 | Keeper as its own system user, **VPS first** | The agent can't read the store or a running command |
| 7 | Proxy for web keys | A script that prints its environment shows only a placeholder |

**Leave out:** password manager connections, rules per agent, automatic replacing at providers, teams, production deployments, sharing sign-ins.

**Test first:** steps 6 and 7 with a real Stripe test key and one real project. They decide whether the stronger sentence can ever appear in the app.

## 9. Mockup briefs

All 1440x900. `This Mac` is the daily Mac mini, `build-01` is the VPS.

### Screen 1. An agent asks for a missing secret

Session on build-01, project `shop`. The card is docked above the composer, 720 wide, amber.

- Title: **"Claude Agent needs STRIPE_TEST_KEY"**
- Quote, grey, labelled "Claude Agent wrote": "To run the checkout tests against Stripe's test mode."
- "Will be used by": `pnpm test checkout`
- Masked field, focused: "Paste or type the value" · eye button
- "Save for": **shop · development** ▾
- "Stored on": **build-01** ▾ · small text "A locked copy stays on This Mac"
- Tick box: "This session only"
- Note with lock: "The ADE doesn't show this value to agents. Commands you approve can use it, and code they run could reveal it. Use a test key."
- Buttons: **Decline** · **Save**

**States**

| State | Copy |
| --- | --- |
| **Asking** | As above. The session list shows "Needs a secret" |
| **Saved** | One line in the chat: "You added STRIPE_TEST_KEY for shop · development. Claude Agent knows only the name." |
| **Declined** | "You declined STRIPE_TEST_KEY. Claude Agent was told." Optional field: "Tell it why" |
| **Value looks wrong** | Amber under the field: "This looks like a live key (sk_live_). This request is for development." **Use another** · **Save anyway**. Also: "This has a space at the end. Remove it?" |
| **Used by a command** | Second card: "Run this with STRIPE_TEST_KEY?", the full command, "On build-01, in ~/shop". **Deny** · **Allow for this session** · **Allow once**. Then in the chat: "Ran pnpm test checkout with STRIPE_TEST_KEY · 14 s · 1 value removed from output" |

### Screen 2. The list

Settings, left list 264, content 720, detail panel 408.

- Header: "Environment" · **Import .env** · **Add**
- Filters: project **shop** ▾ · environment **development** ▾
- Band: "These are the values that commands get in shop · development."

| Name | Value | Machines | Last used |
| --- | --- | --- | --- |
| `DATABASE_URL` | "Secret" | This Mac, build-01 | "4 min ago" |
| `STRIPE_TEST_KEY` | "Secret" | build-01 | "Today 14:02" |
| `NPM_TOKEN` | "Secret · all projects" | 3 machines | "Never" |
| `LOG_LEVEL` | `debug` | All | – |

**Detail panel, `STRIPE_TEST_KEY`:** "Saved 3 days ago for Claude Agent's request". "Used by": "pnpm test checkout · Claude Agent · build-01 · 14:02". **Replace value** · **Change machines** · **Delete…**

**States to draw:** empty ("No variables yet. Add one, or let an agent ask"); machine lost ("3 secrets were on build-01. Replace them at the provider", with a tick for each).

### Screen 3. Create or edit one, with its scope and machines

Sheet, 720 wide. Title: "Add a secret".

1. **Name:** `DATABASE_URL`
2. **Type:** Variable "You can read it later" · **Secret** "You can replace it, not read it"
3. **Value:** Masked field with an eye button
4. **Where it counts:** All projects · **shop** · then **development**, staging, production. Under production: "Agents can't ask for this one. Each use needs your approval"
5. **Which machines:** ticks for **This Mac**, **build-01**, mac-mini. Beside build-01: "Rented server. Its provider and anyone with root access could read it". Link: **Use a different value on one machine**

**Line above the footer:** "2 machines can open this. mac-mini keeps a locked copy without the name."

**Footer:** **Cancel** · **Save**, then the fingerprint or password prompt.

**States to draw:** same name exists ("shop already has DATABASE_URL for staging. This one is for development"); build-01 offline ("build-01 gets it when it connects"); **editing a secret** (title "Edit DATABASE_URL", the value field is empty with "Type a new value to replace it", and removing a machine warns: "build-01 still knows the current value. Replace it at the provider too").

## Conflicts with earlier reports

| Report | It says | Now |
| --- | --- | --- |
| [18](18-shared-configuration.md) | Secrets are "Local, never copied". "Shared secrets" are left out | Keep for sign-ins. Fixed secrets go sealed to chosen machines. |
| [18](18-shared-configuration.md) | Everything shared is readable on every machine | Not these items. They are sealed, names too |
| [14](14-cross-machine-use-cases.md) | Test values are entered once per machine | Enter once, choose machines. Its rule "never copy secrets as part of a task" stays |
| [04](04-remote-servers.md) | API keys in a server file with mode 0600 | Use the keeper. Only the agent's own sign-in stays in a file or variable |
| [02](02-connections.md), [04](04-remote-servers.md) | A separate system user comes later | Bring it forward for the keeper, on the VPS first |
| [08](08-chat-experience.md) | "You gave STRIPE_KEY for this session" | Saved for the project by default, session only as a choice |
| [Plan](../README.md) | "Ignored files and secrets stay where they are" when code moves | Still true. Secrets have their own path |

## Not verified

- **Nothing was built.** The sealed store, keeper and approval rules are my design and need a security review.
- **Reading another process** was tested on one Mac with dummy values, not on Linux. I did not test reading memory.
- **A separate user on macOS** for daemon-run commands: file permissions, Xcode and simulators.
- **Keychain prompts** after updates of a program without a paid Apple account.
- **Which tools accept a local proxy** and its certificate. I tested none.
- **TPM** on your VPS provider.
- **Limiting Bitwarden's MCP server** to a part of the vault. I read its README, not its code.
- **fnox as a library.** I read its docs, not its code.
- **Why OpenCode removed** its experiment.
- **Docker's sandbox page** was read through search excerpts only.

## Sources and versions

Links are inline, read on 31 December 2026. Source code, read in part: Codex `cfbdbdc`, OpenCode `4b7c2b0`, T3 Code `ed10b5a`. fnox 1.59.0 docs and macOS kernel source from their `main` branches. Crate versions and dates come from crates.io.
