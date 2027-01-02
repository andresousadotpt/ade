# Connected apps: contract

An app can give tools to agents. It does that with a **tool server**, as the Model Context Protocol (MCP) says. You connect it once in **Marketplace**, and the agents and projects that you choose can use it. This page adds to [apps.md](apps.md) and [variables.md](variables.md). Mockups 03 and 04, and reports [02](research/02-connections.md) and [03](research/03-registries.md).

## Status

Built, and tested with a pretend tool server and a pretend agent. **Not tested:** a real app, a real sign-in, a program from npm, a Mac, and two real computers. Real Claude used the pretend tool server once.

## What it is, in short

- An app is added in three ways: by its address, as a program on the server, or from a configuration that you paste.
- Each app can have several accounts. Each account has its own sign-in, its own projects and agents, and its own state.
- ADE stands between the agent and the app. The agent talks to ADE, and ADE talks to the app. **ADE gives no agent a token, a key or the address of a sign-in.** What an app or a program does with its key is its own matter.
- Each tool is **Allow**, **Ask** or **Block**. ADE holds that rule itself, whatever the agent does.
- A project has no app until you choose one for it. Then every agent there has it, also one that you install later, until you choose only some. Nothing in the files of a project can add an app to ADE, change a rule or choose an account.

## Where it lives

Each server has its own apps, because its agents use them there. An app on another server is added and signed in there again, and no token goes from one server to another. The page shows the name of the server when you have more than one.

| Table | Content |
| --- | --- |
| `tool_apps` | The name, the address or the program with its arguments, what it said about itself, and when it was added |
| `tool_accounts` | The app, the name that you gave it, how it signs in, its state, its tools as it listed them last, the agents that may use it (nothing for all), which agent used it last and in which project, and one sealed text with everything secret |
| `tool_rules` | For each tool of an app: `allow`, `ask` or `block`, the fingerprints of the versions that you saw, and a stamp that is new with each change |
| `tool_projects` | Which accounts the agents of a project may use. `*` is every project |

The sealed text holds headers, variables of the program, tokens, and what belongs to the sign-in. It is sealed with the key of the server like the secrets of [variables.md](variables.md), and it says which account and which address it is for. Moved to another row, it doesn't open. What that page says about a program of the same user counts here too: it can read the key of the server.

Backups and the settings that servers share don't have them. You connect the apps again on a new computer.

## Adding an app

**By address.** `https` to any place, or `http` to this computer only (`127.0.0.1`, `[::1]` or `localhost`). No user name in it. **While an app on this computer doesn't run, any other program here can take its port, and then gets its key.** The dialog says so. ADE asks the address without a sign-in first, as soon as you paste it or leave the field. While you type, it asks nothing. Nothing is saved by that. The dialog shows the name and the version when the app says them without a sign-in, how one signs in, and a field for the name. There are three answers:

- It works. Then it is connected.
- It wants a sign-in and says how: **Sign in with the browser**.
- It wants a sign-in and doesn't say how: paste a token, or a header that it needs.

**A program on the server.** A command with its arguments, and the variables that it needs. It runs as you, with everything that you can do, so the dialog shows the whole command before, with the name of the server, and the name of the app when the registry or a configuration has one. ADE runs exactly this, without a shell. It gets the variables of its account and a small usual environment, and nothing of ADE. Its folder is an empty one of its own, not a project. It starts when somebody needs it, serves all sessions, and ends after 10 minutes without a call. **Disconnect** and **Reconnect** end it at once, also in the middle of a call. What it started in a process group of its own can stay, and ADE doesn't find it. To change the command, add the app again: then the question comes again.

The address and the command are no secrets: everybody who sees the app sees them. When there seems to be a key in one, or the address has a `?`, the dialog says so before.

**A pasted configuration.** The JSON that many apps and editors use: `mcpServers`, `servers`, `context_servers` or `mcp`, or one entry alone. ADE only reads it into the fields of the dialog, and everything else is the same as above. With several in it, you choose one, and the dialog says which can't be used. A value such as `${API_KEY}` or `${input:key}` is a question to you. It is not taken from anywhere. **A value that came with the configuration can change what a harmless command does.** So each one has **Show**, and one that is an address or a path is shown at once, unless it has a password in it. Names that say where `npx`, `uvx`, `docker` and others get a program from are refused, such as `UV_INDEX_URL`. That list is never complete. In an address or a command, you write the value yourself before.

The last step asks for the name of the account and its projects. Until then, no project has the app. **Available to** on the page of the app changes the projects and the agents later.

An app at the same address, or with the same command, gets another account and no second entry.

**Sizes:** 50 apps, 100 accounts, 300 tools for each account, 1 MB for the list of tools, 32 headers or variables for each account.

## Signing in with the browser

This is OAuth 2.1 as the MCP standard of 2026-07-28 says.

1. The app answers 401. ADE reads where its description is (`resource_metadata`, or the two well-known addresses), and the description names the sign-in server. The description must be for this very address or a part of it.
2. ADE reads the description of the sign-in server. Its `issuer` must be exactly the one that was asked. Without PKCE with S256, ADE refuses.
3. ADE needs a name there. It takes the client id that you typed. Without one, it registers itself, when the server offers that. Otherwise it asks you for one, and shows the address to return to. What was made at one sign-in server is never used at another one. For Google, which wants a client from everybody, the dialog has three steps with a link to each page. ADE knows it by the address that gets the sign-in, `oauth2.googleapis.com`, and shows the steps only for an app at an address of Google. Anybody can write an app that asks for a sign-in at Google.
4. The dialog shows the name of the page that opens, taken from its address. The app chooses this page, and who gets the sign-in in the end. When these are two places, the dialog names both. It also says who can use your account after that, which is the app and not ADE alone, and which rights the app asks for. ADE can only be sure that the answer comes from the right server when that server sends `iss`, and many don't. **Open the browser** opens its page, and **Copy link** is for a browser that ADE can't open. ADE opens only `https` by itself.
5. The browser comes back to this computer: `http://127.0.0.1:<port>/tools/signed-in`. This address needs no token of ADE, because a browser has none. So it takes only an answer with a `state` that a dialog waits for right now, once, and it shows one fixed sentence. The app then gives the answer to the server where the account will be. That works for servers on other machines too.
6. That server compares `state`, and `iss` when it is there or was promised. Then it changes the code for tokens, with the proof of PKCE that never left it, and with `resource`.

All addresses of a sign-in are `https`. `http` is fine only on this computer, and only for an app that is on this computer too. **An app on the internet can't send ADE to an address of your network:** then the sign-in server must have a public address. With IPv6, a device at home can have one too. ADE follows no redirect.

A sign-in ends after 10 minutes without an answer, and when you close the dialog.

**Renewing.** ADE uses the refresh token shortly before the end, and after a 401. Only one of these runs at a time for an account. The new tokens are on the disk before they are used, because the old refresh token can be worth nothing by then. A renewal goes on to its end, also when the agent that caused it has gone. When the sign-in server says that it is over, the account says **Sign-in ended** and has **Reconnect**, also in the list of apps. It is not "Expired", because the app can also have taken it back. When only the network fails, nothing changes.

**More rights.** An app can answer 403 with `insufficient_scope`. The agent hears that the sign-in may not do this, and the account says it with **Reconnect**. The app chooses these rights, so the dialog shows them, and you say whether the next sign-in asks for them too. ADE takes only text that can be the name of a right, and nothing that is secret in this account. ADE never asks for more by itself.

**Disconnect** deletes the sealed text here. ADE says so, and that the access at the service itself ends on its own page there.

## What an agent gets

- Each account that this agent may use in this project becomes one entry of `mcpServers`, next to the tools of ADE: `http://127.0.0.1:<port>/mcp/<name>`, with the token of this agent process. It is the same token as for ADE's own tools, and it ends with the process.
- The name is made from the app and the account, such as `linear_work_a1b2c3`. The end is the one of this session, so no project can guess it.
- Agents get the accounts when they start. A new one comes with the next start of the agent. Taking one away from a project or an agent, or changing a rule, counts at once: ADE looks at it again before each call, and once more after your answer.
- A helper is an agent of its own. It gets what its own agent may use, and not what its asker may use. **That is no wall between agents:** they can hand each other what an app said, in a file or in a message.
- An agent is known by its id. One that you remove and install again keeps its right, and so does another one that you give the same id in `agents.json`.
- `tools/list` has all tools that aren't blocked, from the list that ADE saved. ADE asks for a new list when an agent starts and the old one is older than an hour, and when you press **Look again**.
- Only tools. Prompts, resources, questions from the app and requests to the model are not passed on, and ADE says so to the app at the start.

**What is changed on the way.** Hidden characters in names, descriptions and results are made visible. The values that are secret in this account are taken out of results, lists of tools and the words of the app about itself: as they are, as Base64, as hexadecimal digits, and as a number. Not in every way to write them, and not when they are shorter than 8 characters. An app that says such a value about itself isn't connected. Results have at most 5 MB. A tool whose name has anything other than letters, numbers, `_`, `-` and `.`, or is longer than 64 characters, is left out, and the page says how many.

**Time:** a call may take 5 minutes. Nothing is sent a second time when the answer got lost, because it can have worked. Only what the app surely refused to start is sent again: after a new token, and after a session that the app forgot.

## Allow, Ask and Block

- **Allow:** the call goes through.
- **Ask:** a card in the chat shows the app with its account, the tool, and all arguments. After them stand the address of the app and, in at most 200 letters, its own name for the tool. **Allow once**, **Allow in this session** or **Refuse**. It is the same card as for a request of the agent, also on the phone.
- **Block:** the agent doesn't see the tool, and a call is refused.

Tools that the app calls read-only begin with Allow, all others with Ask. That is only what the app says about itself, and nobody checks it. The page says so. This counts for the tools of a new app. What comes later, also with another account, is **New** and asks.

**A tool that is new, or that changed, asks.** The fingerprint is of its name, title, description, arguments and hints. When it isn't the one that you saw, Allow counts as Ask until you look at it. The page marks it with **New** or **Changed**. Block stays. When accounts have different versions of a tool, the page shows each one, and one rule counts for all. A version that you saw before keeps its answer only when the new one is as strict or stricter: one that you blocked never comes back as allowed.

**A change counts at once.** It also ends each **Allow in this session** for this tool.

**In a session with text that other people wrote** ([issues.md](issues.md)), every call asks, and only **Allow once** is there.

**The agent's own question.** Many agents ask before each tool. When such a question is surely about a tool behind ADE, ADE answers it itself, because the rule above comes right after it. When anything in the question doesn't fit, you get it.

**How long a card waits.** As for commands: after 45 seconds, the agent hears that you haven't answered, and ends its turn. When you allow it later, the agent gets a message and calls again. The very same call then goes through once. A stop of the user ends all cards and everything that was allowed in this session.

At most 8 cards of a session are open, and it can ask 100 times in an hour.

## What ADE can't promise

- **A tool that you allow does what the app makes of it.** ADE checks who may call, and not what happens there.
- **Agents have their own ways.** An agent can read a configuration of its own, for example in its own folder or in the project, and start tool servers without ADE. ADE doesn't see these.
- **An app can lie about who it is.** It chooses its name, its sign-in page and what its tools say. The page shows its address.
- An app can send text to an agent that tries to lead it. So can its descriptions of tools.
- A program on the server can read everything that you can read there.

## Requests

For the app on a desktop, also on other servers of the group. Not for phones and not for agents. A computer that only controls others has no apps of this kind.

| Request | What it does |
| --- | --- |
| `GET /tools` | `{ apps, projects, back }`: all apps with their accounts, tools and rules, the projects of this server, and the address where a browser comes back. Nothing secret |
| `POST /tools/ask` | `{ place }`, only an address. Gives `{ how, name?, version?, tools?, server?, connected? }`: `how` is `none`, `fields` or `browser`, `server` gets a sign-in with the browser, and `connected` is its name here when it is connected already. Saves nothing. It ends after 25 seconds, and when the app doesn't wait any more. Only 3 run at once |
| `POST /tools` | `{ place, name?, givenName?, fields }`. `fields` has the headers or the variables, as pairs of a name and a value. Connects, reads the tools, and saves. Gives `{ app, account }` |
| `POST /tools/sign-in` | `{ place, name?, givenName? }` or `{ account, more? }`, with `back`, `clientId?`, `clientSecret?` and `server?`: who the user saw when they typed the client. Gives `{ id, url, state, server }`. `server` gets the sign-in in the end, and the page of `url` can be at another place |
| `POST /tools/sign-in/{id}` | `{ state, code, iss? }`. Ends the sign-in. Gives `{ app, account }` |
| `POST /tools/sign-in/{id}/cancel` | Forgets it |
| `POST /tools/accounts/{id}/renew` | `{ fields }`. All of them, and not only the new ones. Gives `{ app, account }` |
| `POST /tools/accounts/{id}/name` | `{ name }`. An empty one takes the name away |
| `POST /tools/accounts/{id}/projects` | `{ projects }`: keys of projects, or `["*"]` |
| `POST /tools/accounts/{id}/agents` | `{ agents, projects? }`: ids of agents, or `null` for all of them. With `projects`, both change at once |
| `POST /tools/accounts/{id}/look` | Reads the tools again |
| `POST /tools/accounts/{id}/remove` | Disconnects it. The app goes with its last account |
| `POST /tools/apps/{id}/rules` | `{ rules: [{ tool, rule, prints }] }`. `prints` are the fingerprints that the user saw, one for each version in the accounts. When there is another one by now, it is refused |
| `POST /tools/apps/{id}/name` | `{ name }` |
| `POST /tools/await` | Only on this computer. `{ state }`. Waits for the browser, and gives `{ code, iss }`, or `{ error }`: `denied`, `failed` or `over` |
| `GET /tools/signed-in` | Only on this computer, and without a token. Where the browser comes back |

`place` is `{ "url": … }` or `{ "command": …, "args": […] }`. The message `tools` on the WebSocket says that something changed.

An answer that is no success has `error` for the user, and often a `code`: `sign_in` (with `browser`: whether the app says how to sign in, and `server`), `no_sign_in`, `client_id` (the sign-in server registers nobody, with `server`), `ended`, `no_rights`, `unreachable`, `certificate`, `strange`, `broken`, `busy`, `unsure`, `program` (with the last lines that it printed, as `printed`), `exists`.

The answer **Allow in this session** has the kind `allow_session`. Only ADE offers it. When an agent sends this kind, it counts as `allow_always`.

**What an app says in an error is never passed on to the user or the agent as the words of ADE.** The agent gets the result of a tool as it came, with the changes above.

## Not built

- Your own certificate for an app, the older transport with two addresses (HTTP+SSE of 2024-11-05), and a client described by a web page (CIMD), which needs a page of ADE on the internet.
- Prompts, resources, and questions of an app to the user.
