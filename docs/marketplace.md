# Marketplace: contract

The lists of **Marketplace**: apps that give tools to agents, and agents that you can install. This page adds to [apps.md](apps.md), [connected-apps.md](connected-apps.md) and [real-agent.md](real-agent.md#agents). Mockups 01, 02 and 03, and report [03](research/03-registries.md).

## Status

Built on 1 January 2027. A second agent did the security review, and another one that of the logos. Tested with pretend registries, a pretend npm and a pretend agent, on Linux. The logos of found apps were also tried by hand with the real sites of 60 publishers: 42 had one. **Not tested:** a real installation from the registry, a real npm or uv, a Mac, and a Linux with musl.

## What it is, in short

- **Apps** come from the official MCP registry. **Agents** come from the ACP registry. Each server keeps its own copy of both lists, so they are there without a connection.
- ADE shows who made something, what it runs, its version and what it asks for, **before** anything is connected or installed.
- **Nobody checks these programs.** The registries check who publishes an entry, and that an agent starts. ADE says this where you decide.
- The chosen apps are in **categories**, and each chosen app and each agent has its official logo. Another app has the picture of its publisher, or a letter.
- An agent is installed, updated and removed without a terminal. ADE compares the download with the hash of the registry.
- Skills are not built. The registries have no list of them.

## The lists

| List | Where it comes from | When |
| --- | --- | --- |
| Agents | `cdn.agentclientprotocol.com`, one file | When the page opens and the saved one is older than an hour, and with **Look for news** |
| Chosen apps | 70 entries of `registry.modelcontextprotocol.io`, each by its name | The same, once a day |
| Other apps | A search there | Only when you press **Search the registry**. What it finds is saved |

The registry has more than 100,000 apps, and asks programs not to read it all the time. So ADE doesn't copy all of it. The names of the chosen apps are in `picks.json`, with short words of ADE. ADE also comes with a copy of both lists, and of the pictures of the agents, from the day when it was made.

**What ADE adds to a chosen app**, in `picks.json`: its category, its developer, the addresses of its website, its privacy policy and its terms, its logo, and two examples of what you can ask an agent. ADE doesn't read these pages. Where a page is missing, ADE has found none. Without a search, the page shows the first six of each category, and **See all** opens the rest. When the app is connected, an example opens a new session on its server, with the text filled in. Nothing is sent before you press **Start**.

**ADE sends nothing about you to these places:** no name, no version of the system, and the words of a search only after you press the button. The icons of agents come from the same address as their list. The logos of the chosen apps come with ADE. Only the logos of apps that a search found are somewhere else, see below. npm and uv, which ADE starts for some agents, say more: their own version, your system, and what your own settings of npm or uv tell them.

Without **Look for news**, ADE waits a minute before it asks the same registry again. When you open the page of a found app, ADE looks whether the registry still has it. When it was taken back, it goes, with the words **The registry doesn't have this app any more**.

An answer is read with care: at most 8 MB, in 30 seconds, without following a redirect. An entry that ADE can't read is left out, and so are all after the first 500 agents. The page says how many. The pictures of all agents have 4 MB and two minutes together, and go when no agent has them any more. When an answer has no entry, or less than half of the saved list, ADE keeps the saved one. At most 1,000 found apps are saved, and the oldest go first.

## The logos

| Of | Where it comes from |
| --- | --- |
| A chosen app | ADE itself: `packages/ui/src/logos`, from the website of the company. They are trademarks of their owners, and ADE only uses them to name the app |
| GitHub and GitLab | ADE itself |
| An agent | The registry of agents |
| Another app | Its **publisher**, because the registry has checked that one: the picture of its account at `github.com`, or the icon of its website |
| A connected app | The chosen app with the same address or package. Or a found one, if its address is at the domain of its publisher, or if nobody else names its package. Otherwise a letter |

**The server asks the site of a publisher** when the row of its app is on your screen for the first time. That site, and each site that it leads to, then sees the address of your server and the words `ade/<version>`. ADE doesn't send what you searched for, but the publisher can guess that somebody at this address found its app, and when. ADE keeps the picture for 30 days, and asks a site without one again after 7 days. A site that gives no answer in 8 seconds is asked again after 10 minutes at the earliest.

ADE looks for `apple-touch-icon.png` and `favicon.ico`, and then for the links in the start of the page. It looks at the domain of the publisher and not at the one above, which can be the host of many sites. It follows at most 3 redirects, only with `https`, only at the normal port and only to public addresses. It takes PNG, JPEG, WebP and ICO, and decides by what is in the file. A picture has at most 128 KB and 1,024 points at a side, and it must not move. **No SVG:** a small one can hold the whole window for minutes. The drawings of the agents, which are SVG, may have only simple shapes. ADE keeps at most 500 of them, with 16 MB together.

**An app that has the name of another one, or hidden characters, has only a letter.** But a logo proves nothing: every publisher chooses its own picture. What counts is the name of the publisher below it.

## What an entry says

- **Who made it.** For an app, the registry has checked that the publisher owns the domain or the GitHub account in its name: `com.notion/mcp` is from `notion.com`. For an agent, the names are only what its entry says.
- **At its own address:** an app whose address is at the domain of its publisher. Other apps say **From somebody else**, or that they run on your server.
- **Hidden characters** in a name or a description are shown by their codes, and the entry says so. In an id, an address, a command, a package or a version they are not allowed: such an entry is left out. A version has to be an exact one, such as `1.2.3`. npm would read `1.2` or `beta` as a wish, and could get something else later.
- **A name like another one.** ADE compares names without accents, capitals, signs and letters of other alphabets that look the same. When an entry has the name of a chosen app, of GitHub or GitLab, and isn't the one from that publisher, it says: **Not from notion.com**. For agents, the same counts for the names of the agents that come with ADE's own copy.

## Connecting an app

**Connect** opens the dialog of [connected-apps.md](connected-apps.md#adding-an-app) with the fields filled in. Nothing else is different: the rules, the sign-in and the accounts are the same.

- An address with the newer transport is used directly. The headers that the entry names become questions.
- A package of npm runs with `npx -y <package>@<version>`, and one of PyPI with `uvx <package>==<version>`. The exact version is always there, and you see the whole command before. The variables that the entry names become questions, with its words about each.
- Other kinds (Docker, NuGet, MCPB, Cargo), the older transport, and values that belong inside of an address or a command can't be filled in. The page says that, and links to the page of the project.

An app that is connected already shows its state and its page. That depends on the address or the package, and never on the name.

## Agents

An agent comes in one of three ways. ADE takes the first that works on the server:

| Way | What ADE does | Who checks the download |
| --- | --- | --- |
| A program | Downloads it for this system, compares it, and unpacks it | ADE, with the SHA-256 of the registry. Some entries have none, and the page says so before |
| A package of npm | `npm install` into a folder of its own, without the scripts of packages, and without packages from Git. Needs Node.js. ADE compares the version after that | npm, with the hashes of its own list |
| A package of PyPI | Nothing. `uvx` gets it at the first start. Needs uv | uv, with the hashes of its own list |

**Before:** a dialog shows the maker, the version, the licence, the address of the download or the package, and the whole command with its variables. It says that the agent runs as you, on which server, and that the registry only checks that it starts. The entry that is installed is exactly the one that this dialog showed. When the registry has something else since then, the dialog keeps what it showed, says so, and installs nothing until you looked at the new one. **Other packages that a package of npm or PyPI needs** are not in the dialog. npm chooses them at the installation, and uv at the first start.

**The download:** only `https`, at most 5 redirects, only to public addresses, at most 2 GB, and at most three hours. ADE looks for the room before. The hash is of the whole file, and it is compared **before** anything is unpacked. A wrong one removes the file, and the page shows both hashes. The download can be stopped, and it ends with the server.

**Unpacking:** `.tar.gz`, `.tar.bz2`, `.zip`, or the program alone. Each file must stay inside of the folder: no full paths, no `..`, and no link that leads out. At most 50,000 files and 6 GB. Everything in the archive counts, also what ADE skips, and **Stop** ends it at any point. The command of the entry must begin with `./` and be a file in there. An entry with variables that change how programs start is left out, as in [variables.md](variables.md).

**Where:** `<data>/agents/<id>/<version>-<random letters>`. ADE keeps what it needs to start the agent in its database, and doesn't ask the list again.

**Update:** the new version gets its own folder. Sessions that run keep the old one, and the next start takes the new one. The old folder goes when no session uses it, and at the next start of the server. Nothing is updated by itself.

**What went wrong** stays in the row of the agent until the next try, or until the registry has another entry for it. A wrong hash shows both hashes, and npm shows its last lines.

**Remove:** not while a session with it works. Sessions that do nothing end first. The sessions stay and can be read. What the agent saved in your home folder, such as its sign-in, stays, and the dialog says so.

**Logos.** ADE comes with the drawings of the agents that the registry had when this version was made, so an installed agent has its logo without a connection. Others are fetched with the list. The registry wants drawings of one colour. Claude's has its own colour in `agent-icons.json`.

**Ready or not.** An installed agent says [how its last use went](real-agent.md), and on which other servers it is, as far as this app knows now. One that was signed out has **Sign in** in its row, and "Needs attention" shows it, too. The button beside the search says which server the list is about.

**An agent from `agents.json`** comes first. The page shows it, and ADE doesn't change that file.

**The mode that asks.** The registry doesn't say how an agent is told to ask before it changes something. For a few, ADE knows it, from `known-agents.json`. That counts only for the package or the address that stands there, and not for another program with the same id. All others begin with the notice from [real-agent.md](real-agent.md#safety-rules), **decides by itself when to ask**, and the dialog says it before.

**A server with a given token** (`ADE_TOKEN`) installs nothing, and doesn't start what was installed before. Agents could read this token, as [real-agent.md](real-agent.md#safety-rules) says.

An agent that is installed can also be stopped by the limits of your computer, such as a system that is too old. ADE doesn't start it to find that out. The first session says it.

## Requests

For the app on a desktop, also on other servers of the group. Not for phones and not for agents. A computer that only controls others has the lists of apps and can search, but it installs no agents.

| Request | What it does |
| --- | --- |
| `GET /market/agents` | `{ agents, icons, others, readAt, problem, leftOut, canInstall }`. The saved list. `icons` has each picture once, by the address that stands in `icon` of an agent. Each agent has the `way` that works here, what it `needs`, its `print`, and `installed`, `update`, `gone`, `job` and `failed`. `others`: agents that only `agents.json` has |
| `GET /market/apps` | `{ apps, readAt, problem }`. The chosen apps and those that were found before. `pick` has what ADE adds to a chosen one, and is `null` for the others |
| `GET /market/logo?app=` | The logo of an app that was found before, or `204` when it has none. Only for an app in the saved list |
| `POST /market/look` | `{ what: "agents" \| "apps", force? }`. Reads the list again when it is old, or always with `force`. Or `{ app }`: looks whether the registry still has this one |
| `POST /market/search` | `{ text }`. Asks the registry, saves, and gives `{ names }` |
| `POST /market/agents/{id}/install` | `{ print }`: the fingerprint of what the user saw. Starts it, also for an update |
| `POST /market/agents/{id}/stop` | Ends the installation |
| `POST /market/agents/{id}/remove` | Removes it |

The message `market` on the WebSocket says that something changed. While something downloads, it comes at most once in half a second. With `agents: true`, the agents of this server changed too, and the apps ask for `GET /agents` again.

`problem` of a list: `unreachable`, `busy`, `strange` or `fewer`. `code` of what went wrong with an agent: `hash` (with `expected` and `got`), `download`, `room`, `unpack`, `npm` (with `printed`), `server`.

For the tests, `--market-test <origin>` stands for both registries, and `<origin>/logos/<host>` for the site of a publisher. It must be on this computer, and only then can a download come from here, and without `https`. The app passes on `ADE_MARKET_TEST`. All app suites set it, so that none of them asks a real registry.

## What ADE can't promise

- **A hash says that the file is the one from the registry.** It doesn't say that the program is good, or that the registry is right.
- The registry and the page of the download can go away. An agent that is installed goes on.
- The comparison of names finds simple tricks, and not each one. A logo can imitate another one, and ADE doesn't compare pictures.

## Not built

- Skills, ratings, numbers of users, and updates by themselves.
- Windows, and programs for Linux with musl when the entry has none.
