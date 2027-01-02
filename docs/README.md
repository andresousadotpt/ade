# ADE: plan and decisions

Last updated: 31 December 2026.

This is a personal app for running coding agents on your own machines, from a Mac, other desktops and a phone. The first parts work on a Mac and an Android phone. See the [build order](#build-order). This page sums up the mockups and the research. If a report disagrees with this page, this page is right.

**How to read it.** "Decided" means you chose it. "Proposed" comes from the research and still needs your yes.

## Goals

1. **Runs on several platforms.** Desktop, phone, and servers with macOS or Linux.
2. **Very fast.** Speed has numbers, and a change that breaks them fails the build.
3. **Any agent, any machine.** Claude, Codex, OpenCode and others work side by side and can hand each other tasks.
4. **Your machines, no middle server.** Traffic goes directly between your devices.

## Decided

| Topic | Decision | Report |
| --- | --- | --- |
| Reaching servers | Tailscale first. SSH only installs the server, and never carries agent output | [04](research/04-remote-servers.md) |
| Computer use | Cua Driver, for all agents | [11](research/11-cua-driver.md) |
| Desktops | They belong to a server, which starts and stops them as needed. Never one per session | [12](research/12-virtual-desktops.md) |
| Links between servers | Each link has its own permissions, shown on a map | [14](research/14-cross-machine-use-cases.md) |
| GitHub and GitLab | Two apps of the marketplace, with access tokens as well as browser sign-in | [09](research/09-github-gitlab.md) |
| Accounts | Every app can have several accounts, each with a name of the user. The screens never say "code hosts" | [Apps](apps.md) |
| Phone | A phone app is part of the product | [16](research/16-phone-app.md) |
| Desktop app | Electron with TypeScript and React. It passed the first speed test | [15](research/15-multiplatform-and-speed.md) |
| Roles | On first run, a computer becomes a server and client, or a client only. Any computer can be a server. Phones are always clients, and run no agents | [20](research/20-onboarding.md) |
| Onboarding | The app has one. For permissions, it opens the right page of System Settings and shows what to do there | [20](research/20-onboarding.md) |
| Role names | "Run agents here" (server and client) and "Only control other computers" (client only) | [20](research/20-onboarding.md) |
| Screen access | A step in the onboarding. People can skip it, and it says they can turn it on later in Settings | [20](research/20-onboarding.md) |
| Signing in to agents | One flow for all agents, from the ACP standard. The agent lists its sign-in methods, and ADE shows them. The agent opens the browser, or its login runs in a terminal inside ADE. ADE never reads the credentials | [Real agents](real-agent.md#part-two-signing-in-for-every-agent) |
| macOS versions | Current and older ones. The permission helper has two versions: drag the app up to macOS 27.2, click + from 27.3 | [20](research/20-onboarding.md) |
| Servers | Every server runs the same program. You can remove any of them without losing configuration | [18](research/18-shared-configuration.md) |
| Shared settings | Settings that affect other machines are always shared. Any server can read and change them | [18](research/18-shared-configuration.md) |
| Other settings | Settings that don't affect other machines, such as appearance, stay on each one. You can choose to sync any of them | [18](research/18-shared-configuration.md) |
| Backup | Optional, and set up by the user: an encrypted file saved anywhere, or a Git repository | [18](research/18-shared-configuration.md) |
| Computer use rules | Set per machine and per link. The Mac you work on asks first | [13](research/13-computer-use-experience.md) |
| Environment variables and secrets | Create them once and share them between agents and servers. An agent can ask for one, you type it in the app, and the app never shares the value with the agent | [19](research/19-environment-and-secrets.md) |
| Limits of the first version | Accepted: code run by an approved command could reveal a secret. Use test keys only | [19](research/19-environment-and-secrets.md) |
| Separate system user for secrets | Yes. The installer asks for an admin password, on the VPS first | [19](research/19-environment-and-secrets.md) |
| Password managers | Later, as ordinary marketplace apps that agents can use to fetch secrets. Environment variables come first | [19](research/19-environment-and-secrets.md) |
| Apple developer account | Not now, later. The first phone version must work without one | [15](research/15-multiplatform-and-speed.md) |

## Proposed

| Topic | Proposal | Main reason | Report |
| --- | --- | --- | --- |
| Sharing configuration | Every server keeps a full copy. Clients read it from a server. The machine that makes a change signs it. No leader | A leader needs most machines awake. Signatures show where each change came from | [18](research/18-shared-configuration.md) |
| Giving a machine more access | The machine that would be opened up asks you first, whichever server the change came from | Any server can change settings, so a hacked one could otherwise give itself access to your Macs | [18](research/18-shared-configuration.md) |
| Using a secret | The server runs commands you approve with the value, and removes it from the output | The agent is not shown the value. Code that the command runs could still reveal it | [19](research/19-environment-and-secrets.md) |
| Storing secrets | Encrypted for the machines you choose. Other machines can't open them or see their names | A hacked server exposes only its own secrets | [19](research/19-environment-and-secrets.md) |
| Protecting web keys further | Add them to requests through a local proxy | The agent's code never holds the key | [19](research/19-environment-and-secrets.md) |
| Signing on the Mac | One free, self-made certificate from the first build | macOS can forget permissions when the signature changes | [20](research/20-onboarding.md) |
| Program on each machine (the daemon) | Rust, one file, with SQLite | Installs easily and leaves memory to the agents | [15](research/15-multiplatform-and-speed.md) |
| Phone app, first version | A web app added to the Home Screen | Needs no Apple account, and can receive notifications | [15](research/15-multiplatform-and-speed.md) |
| Phone app, later | The same interface code in a Capacitor shell | One codebase for one developer | [15](research/15-multiplatform-and-speed.md) |
| Live data | WebSocket for events, HTTP for history and files | Simple, and works on every platform | [15](research/15-multiplatform-and-speed.md) |
| Approving from a phone | Only in the app, with the full command visible. The lock screen can only reject | A quick tap should not run a command you have not read | [16](research/16-phone-app.md) |
| Phone notifications | Web notifications first. With a paid Apple account (99 USD a year), each server sends them directly to Apple, encrypted | Neither way needs a server run by us | [16](research/16-phone-app.md) |
| Bots | No separate bots. Saved setups and schedules instead | Projects and Git already hold the lasting knowledge | [17](research/17-bots.md) |

## How it fits together

```text
Desktop app          Phone app
     \                  /
      \   Tailscale    /      WebSocket for events, HTTP for history
       \              /
  ADE server on each machine  <-- direct, permitted links -->  other ADE servers
       |- agents, started as local processes over ACP
       |- sessions and history (SQLite)
       |- Git worktrees and terminals
       |- connected apps (MCP)
       |- schedules
       `- desktops and simulators, lent to one session at a time
```

- **The server owns the work.** Agents keep going when every app is closed.
- **Apps are viewers.** They show saved data at once, then ask for what they missed.
- **Code moves between servers as Git data.** Ignored files and secrets stay where they are.

## Desktops

| | Ubuntu server | Mac |
| --- | --- | --- |
| More sessions need one | Starts another, up to a limit of 1 to 4 | They wait in line for the one desktop |
| A session finishes | Deletes the desktop | Cleans it and passes it on |
| Nobody needs one | None are running | The desktop stays, free |
| iPhone simulators | Not possible | Separate from the desktop, so several can probably run |

- A session borrows a desktop at its first desktop action, and never shares it.
- On This Mac, computer use is off until you allow it for a session.
- Separate desktops prevent accidents. They do not protect against a hostile agent, because all sessions run as the same user.

## Speed targets

These are targets. With made-up sessions, a Mac met all of them except "Live again after sleep", which is not measured yet. See the [results](speed-test.md#results-of-step-1).

| Action | Target |
| --- | --- |
| Start the app and read a saved session | 1 second |
| Switch to a saved session | 100 ms |
| Key press to letter on screen | 33 ms |
| New text arrives to text shown | 33 ms |
| Open a diff of 10,000 lines | 200 ms |
| Scroll a session of 50,000 events | 99% of frames on time |
| Live again after sleep, on a direct connection | 1 second |
| Desktop app memory, with 20 sessions | 600 MB |
| Server memory, with 20 sessions, without the agents | 150 MB |

Four rules do most of the work:

1. Show saved data first, then update it.
2. Send only what is new. Load long output when someone opens it.
3. Draw only the rows on screen, at most once per frame.
4. Avoid endless animations. "Running" should be a still icon with a timer.

## Test before building further

| Test | Why it comes first |
| --- | --- |
| Replay a session of 50,000 events on an iPhone | It decides whether the phone version is fast enough. The Mac passed, so Electron stays |
| Cua Driver on a Mac with no monitor, after a restart | Using a Mac as a server without a screen depends on it. Needs a spare Mac, so it comes later |
| Type on a Mac while two agents use other windows | It shows whether agents can share the Mac you work on |
| Cua Driver on Ubuntu 24.04 in a TigerVNC desktop | Only the version in Ubuntu 26.04 has a published test |
| A Home Screen web app that gets notifications and talks to several servers | The first phone version depends on it. It is [built](phone.md#other-servers): the phone reaches the others through its own server. No real phone or push service was tried |

## Build order

1. The speed test above, with one real agent. The part with made-up sessions is done, and [every measure passed](speed-test.md#results-of-step-1). [Claude, Codex and OpenCode work](real-agent.md#results) through the server, and the app has [one sign-in for every agent](real-agent.md#part-two-signing-in-for-every-agent). A real login has not been tried yet. The [phone app](phone.md#results) works on a real Android phone by cable. Next: the same over Tailscale.
2. Sessions on one machine: chat, approvals, changes and terminal. The first round is [done](sessions.md): the layout, real changes, separate copies, questions, model choice and terminals for each session. The second round is [done](chat.md): images, waiting messages, plans, folded runs, files and Settings. Both were [tried with real agents](chat.md#status). Since then, text can be [found in a whole session](find.md), and a project has [commands](project-commands.md) for each new copy and as buttons. You can [go back](going-back.md) to an earlier message, and give one task to [several models](several-models.md). An agent can show a [page or a chart](pages.md) in the chat.
3. Environment variables on one machine: the agent's request, approved commands and hidden output. [Built](variables.md#status), and a second agent did the security review. A try with real agents is still open.
4. A second machine over Tailscale, with shared settings and variables, backup and restore. The server part of shared settings is [built](shared-settings.md#status), and a second agent did the security review. So are the [pages for several servers in one app](servers.md#status). A try with two real computers is still open. A server is [installed over SSH](install.md#status). [Variables for the servers that you choose](server-variables.md#status) are built, and so are [backup and restore](backup.md#status). A computer that [only controls others](first-run.md#status) is possible, and the app starts with that question.
5. Phone: session list, approvals, questions and results. [Built](phone.md): also new sessions, changes, the other servers through the one that the phone is connected to, opening without a connection, and notifications. Only the first version ran on a real phone.
6. GitHub and GitLab, connected apps, and the marketplace. The marketplace has [GitHub and GitLab](github-gitlab.md#status), with several [accounts](apps.md) for each. [Issues and reviews](issues.md#status) is built: a session from an issue, a request from a session, and answers to comments. So are [connected apps](connected-apps.md#status), whose tools agents use through ADE, and the [lists of the registries](marketplace.md#status), from which agents are installed without a terminal.
7. Links between servers, starting with "build and test on another machine". [Built](links.md#status): the map, a rule for each link, and commands on another server with the code of the session. A second agent did the security review. Two real computers were not tried. [Agents that work together](helpers.md#status) are built on it: an agent hands a part of its work to another one, here or on a linked server.
8. Computer use on Ubuntu, then on a Mac with iPhone simulators.
9. Saved setups, then schedules together with their limits. Built: the [setups](setups.md#status) and the [schedules](schedules.md#status).
10. [Settings](settings.md#status): which ones count for all computers, which ones stay on each, limits of use, and deleting old sessions. Built. Also [what follows when a computer goes](removing.md#status).
11. How much the agents worked: time, turns, tokens and cost, and a year in review. [Built](usage.md#status).
12. A [warning](problems.md#status) when a server is almost out of disk space, in the app and on the phone.
13. An app that can be [installed](installed-app.md#status). Built for Ubuntu and Debian, and not published. A Mac is open.

## Still open

- **Confirming more access.** Can a Mac ask for a password that agents can't get around, from Electron and without a paid Apple account? If not, an agent on that Mac could confirm the change itself.
- **Server port or Tailscale Serve.** The mockups show a port open only to your tailnet. Report 15 suggests Tailscale Serve, which adds HTTPS but publishes machine names in a public certificate list.
- **Without an Apple account.** The Home Screen web app has no Live Activities, and the desktop app can't update itself on a Mac. Still to check: whether web notifications on iPhone can have a **Reject** button.
- **Saved sign-ins for scheduled runs.** Until these exist, a run that meets a sign-in page stops and waits for you.
- **Claude subscriptions in the public version.** Anthropic allows signing in to the unmodified Claude Code, but says that other developers may not [offer Claude.ai login in their own applications](https://code.claude.com/docs/en/legal-and-compliance). T3 Code and OpenBot start Claude Code's login from their app. In ADE, Claude's own adapter offers its login through ACP, like every other agent. [OpenBot's page](https://github.com/openbot-hub/openbot/blob/HEAD/docs/provider-terms.md) calls this "not clear" for your own work and says Anthropic has not confirmed it. Ask Anthropic before a public release.
- **Permissions after an update.** Does macOS keep them with a self-made certificate? Not tested.

## Mockups

The design file is [design/ade.figcraft](design/ade.figcraft). A picture of each screen is in [design/mockups](design/mockups).

| Screens | Content |
| --- | --- |
| 01 to 04 | Marketplace, agents, app details, connecting an app |
| 05, 06, 10, 12 | Session, new session, composer, session panels |
| 07 to 09, 18 | Servers, server details, adding a server, server map |
| 11 | Agents working together |
| 13 to 15 | Issues, your changes, connecting GitHub and GitLab |
| 16, 17, 19 | Questions, finished run, image viewer |
| 20, 21 | Usage, year in review |
| 22, 23 | Check on another machine, computer requests |
| 24, 25 | Desktops on Ubuntu, desktop and simulators on a Mac |
| 26 | Schedules |
| 27, 28 | Phone |
| 29, 30 | Shared settings; adding, removing or losing a machine |
| 31, 32, 33 | An agent asks for a variable; the list of variables; creating, using and replacing them |
| 34, 35, 36 | First run: choosing the role, the first task, and client only, joining and changing the role |
| 37, 38 | Permission helper for macOS; first run on a phone |
| 39 | First run: the step for screen access |
| 40, 41 | Settings, and searching them |
| 42 | Signing in to any agent: its own methods, the browser, a terminal, and problems |
| 43 | A server that is almost out of disk space: the sign, the card, its stronger level, how to dismiss it, and the phone app |
| 44 | The agent makes its context smaller |
| 45 | One field for everything, with Cmd+K |
| 46 | One task for several models: the form, the list, the page that compares them, and keeping one |
| 47 | A page of an agent in the chat, in the whole window, and on the phone |
| 48 | A schedule that something starts: the form, its page, and the key for requests |
| 49 | The installed app: starting with the computer, and a newer version |

## Research

| Report | Question |
| --- | --- |
| [01](research/01-acp.md) | How do we talk to agents, and where does the agent list come from? |
| [02](research/02-connections.md) | What happens behind "Connect"? |
| [03](research/03-registries.md) | Where do marketplace entries come from? |
| [04](research/04-remote-servers.md) | How do agents run on remote machines? |
| [05](research/05-ui-references.md) | What should it look like? |
| [06](research/06-openbot.md) | How does OpenBot work? |
| [07](research/07-chat-protocol.md) | What must the chat show and answer? |
| [08](research/08-chat-experience.md) | What should the chat do at each moment? |
| [09](research/09-github-gitlab.md) | How do GitHub and GitLab fit in one place? |
| [10](research/10-usage.md) | What can a usage screen honestly show? |
| [11](research/11-cua-driver.md) | Can Cua Driver give every agent computer use? |
| [12](research/12-virtual-desktops.md) | How do servers share desktops? |
| [13](research/13-computer-use-experience.md) | How do you watch and control computer use? |
| [14](research/14-cross-machine-use-cases.md) | What are several machines good for? |
| [15](research/15-multiplatform-and-speed.md) | Which technology is multiplatform and fast? |
| [16](research/16-phone-app.md) | What should the phone app do? |
| [17](research/17-bots.md) | What should we take from OpenBot's bots? |
| [18](research/18-shared-configuration.md) | How do machines share configuration without a main one? |
| [19](research/19-environment-and-secrets.md) | How do agents and servers share secrets safely? |
| [20](research/20-onboarding.md) | What happens on first run, and how do we ask for permissions? |
