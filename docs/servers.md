# Several servers in one app: contract

Step 4 of the [build order](README.md#build-order). It builds on [shared-settings.md](shared-settings.md), which says how servers know each other. What [sessions.md](sessions.md), [chat.md](chat.md) and [variables.md](variables.md) say still counts for each server.

## Status

Built on 1 January 2027, and tested on Linux with three servers on one computer. In one run of the app suite there, with three servers and two of them at work, 15 switches between sessions took 33 to 50 ms, and a key was on the screen after 2 to 17 ms. Not tested: a Mac, two real computers, and a slow connection of Tailscale.

## Words

- **Home:** the server that the desktop app starts on its own computer.
- **Group:** the computers that share settings. The servers in the app are the machines of the group of its home, without those that [only control others](first-run.md).
- **Pass:** a random text that lets an app in on another server for some hours.

## Included

1. The section **Servers**: a list, a page for each server, **Add server**, **Remove**
2. The app connects to each server directly, and shows all sessions in one list
3. Saved data first. **Reconnecting** and **Last seen** for each server alone
4. A new session asks for the server
5. **Environment** moves from Settings to Servers, and shows the variables of all servers, see [server-variables.md](server-variables.md)

## Not included

- **Installing ADE on a computer without a screen.** That comes with the installer.
- **Making a computer reachable.** The door listens on `127.0.0.1`. To use it from another computer, something has to carry it there, such as `tailscale serve --tcp`. ADE says so and does not start it.
- **Agents that use another server.** That is a [link](links.md), with a rule of its own. What is here is only for the user's app.

## Who may use a server

A machine of the group can change shared settings. **That alone does not let its app use another server**, because then one hacked machine would control all of them. So each server keeps, for itself, which machines' apps may use it. This is not shared, and only an app that may use the server already can change it.

- It starts with no for everybody.
- On a computer that joins with an invitation, the user can say yes for the computer that made the invitation: "Let the app on This Mac use this computer". The box is off until the user ticks it.
- On the page of a server: "Apps that can use it", with a switch for each other machine. Beside it are its address and the first 16 digits of its key, and before a yes the app asks once more. Any machine of the group can change the name of another one, so a name alone says nothing. The page of each server shows its own key to compare. It can also add a machine whose key begins the same, but nobody can come in with a key that was made up.
- An app that may use a server may do everything that the app on that computer can: start agents, open terminals, answer requests, change variables. The switch says so.
- **It gets no pass for a third server from there.** But it can start an agent there, and that agent can do all that the computer can. So who uses one server can also get to the servers that let that computer in.
- A machine that is removed from the group loses this as soon as this server hears of the removal, and its open connections end. The same when the switch is turned off. A request that had begun stops there, too, and its connection closes. Only two things are finished then, so that no half of a separate copy stays: a new session, and the removal of a copy. Such a session stays, and its agent can start after the switch was turned off.
- **A no counts at once, also when it can't be saved**, for example on a full disk. The app says so, and the server tries again until it is saved, and once more when it stops. An app that turns itself off loses its connection with that, so it can't hear whether it was saved, and says so before. The same counts for a removal: when it can't be saved, the machine stays in the group for now, but its app is out. When it could not save it by then, or is killed before, the old yes is back after a restart.
- What an app set up before that stays: agents that run, paired phones, variables, machines that it invited, and other apps that it let in. Look through them when a machine was hacked. Also turn that server off on the servers that let it in.
- So does one with a split history, because somebody else can have its key. See [shared settings](shared-settings.md#a-change).

**What it doesn't protect.** Agents run as the same user as the server, so an agent can read the key of its own machine, and get a pass with it. An agent on This Mac can therefore use every server that lets the app on This Mac in. The page says so next to the switch.

- **A server that you use can be hacked, too.** It can show you what it likes in its own sessions and on its own page, and it can read everything that you send it: messages, images, and values for its variables. It can't do that to the other servers, because nothing that is for one goes to another.
- The app checks the shape of what it shows for all servers together: every message, sessions, turns, agents and their choices, waiting commands, variables, the group and the facts. A message that makes no sense ends that connection, and the next one comes later each time. An answer that makes no sense counts as no answer. What an event says about its row is only checked where it is used, and an error there stops its own session only. And when one part of the page can't be drawn, the others stay. An id that is there twice makes no sense either, because the page would leave one of the two behind. What was saved is checked again when it is read, as far as the list above goes.
- There is no limit for how much it sends, so it can still use up the memory of the app or make it slow. Remove it, or turn off what carries it. Home and its agents go on, because they are another program.
- **Names:** a machine of the group can change the names of all others. In menus, such as the one for a new session, only the name is there. The page of a server shows its address and its key.

## How an app gets in

```text
app  -- POST /servers/:id/pass -->  home  -- POST /machine/pass, signed -->  the other server
app  <------------- pass ---------  home  <------------ pass, signed ------
app  ========= HTTP and WebSocket with the pass ========================>  the door of the other server
```

- The key of a machine never leaves its server, so home asks for the pass. After that, the app talks to the other server itself. When home stops, open connections and passes still work.
- A pass is 32 random bytes. The server keeps it in memory only, for 12 hours, and at most 20 for each machine. A WebSocket that is open goes on after that, until the switch is turned off. It counts only on the door for machines, and never on the port of the app.
- All traffic is http. What carries it to the other computer has to encrypt it, or someone on the way can read the pass.

| Request on home, with the app's token | Answer |
| --- | --- |
| `POST /servers/:id/pass` | Only here, and not on the door. `{pass, expiresAt, address}`. The address is the one where that server showed its key, so the pass may only go there. `403`: that server does not let this app in. `404`: not in the group. `502`: it does not answer, or something else has its address. All with `{error}` |
| `POST /shared/control` | `{machine, allowed}`. Whether the app of that machine may use this server |
| `GET /about` | What this computer is, and how busy. See below |
| `GET /processes` | What the agents use, and the ports where programs listen. See below |
| `GET /port/:port` | A way to one of those ports, for the browser beside the chat. See [beside-the-chat.md](beside-the-chat.md) |

`GET /shared` gets `control: boolean` for each machine. `POST /shared/join` gets `control: boolean`, for the machine that made the invitation.

| Request on the door for machines | Answer |
| --- | --- |
| `POST /machine/pass` | Signed like the others: `{to, challenge, nonce}`. The answer is `{to, nonce, pass, expires_at}`, with a pass of `null` when the app of that machine may not use this server |
| Every request of the app's port | The same answer, with the pass in the place of the token: in `Authorization`, and in `hello` of the WebSocket |

The door checks a pass before it reads anything else. It allows only the origins of the app, and no `Host` is checked, because the address can have any name and there are no cookies. `/servers/…/pass`, `/mcp`, `/terminal/…` and the requests for the speed test are not there. When the machine was removed or the switch was turned off, every connection that came in with one of its passes closes, and a WebSocket gives the code 4401.

```ts
type About = {
  system: string                     // "Ubuntu 24.04, x64"
  version: string                    // of ADE's server
  upSince: number                    // when the server started
  cpu: { used: number; cores: number }          // used: 0 to 1, over all cores
  memory: { used: number; total: number }       // bytes
  disk: { free: number; total: number }         // where the data folder is
  tookMs: number                     // the work on the server, so that the rest is the way there and back
}
```

## In the app

**One client for each server.** Each has its own connection, its own saved data and its own state. Nothing of one waits for another.

- The id of a session from another server gets the whole key of the machine in front: `3fa9…~s-12`. Not only a part of it, because another machine can begin the same. The ids of home stay as they are. So everything that the app keeps by session id works as before.
- Home says which servers there are. The app keeps that list, so it can show them and connect before home has answered.
- The page may still only connect to `127.0.0.1`. For another computer, the program around the page opens a port on `127.0.0.1` and passes every byte to the address that home gave it with the pass. It reads nothing. For each connection it looks up the name of that computer again. Whoever can change what that name means can get the pass, just like someone on the way.
- The times between attempts grow to 15 seconds. A click, a window that comes back, and a network that comes back try again at once.

| State of a server | When | The list of sessions shows |
| --- | --- | --- |
| Ready | Connected | The state of the session |
| Connecting | The first attempt | The saved state |
| Reconnecting | The connection was lost less than a minute ago | **Reconnecting** for sessions that were running or waiting |
| Offline | Longer than that, or never reached | **Last seen 2h** for those |
| Does not let this app in | It said so | The saved sessions, until the server is removed |

- While a server is away, its saved sessions can be read. Nothing can be sent, and the composer says why.
- The list of sessions sorts all servers together. The filter can show one server.
- When a server is removed, its saved data is deleted from this app: sessions, chats, and the last folder and agent. Its images are never saved. The port that led to it closes. After that, nothing that was meant for it goes to another server, also not from a dialog that is still open.

**The page of a server** has five tabs:

| Tab | Content |
| --- | --- |
| Overview | The connection with its time there and back, the system, the processor, the memory, the disk, the version and how long it has been up. Its sessions, with the memory of each agent that runs. Its agents with their version and [how their last use went](real-agent.md), with **Sign in** when that is the next step, and those that only other servers have, with **Install** |
| Projects | The folders where agents worked, the last used first, with **New session** |
| Apps | The connected apps there, with their state |
| Ports | Where programs listen, whose agent started them, and whether other computers could come in. For another server, **Copy command** gives `ssh -N -L …`, which opens the port on this computer. ADE doesn't run it. Without a place that ssh can go to, such as with only 127.0.0.1, there is no command |
| Settings | Its name and address, its [separate copies](problems.md#in-the-app), when the user asks for them, its settled sessions and [the clean-up](settings.md#clean-up), "Apps that can use it", what agents of other servers may do there, **Remove** and **Uninstall** |

- The numbers are asked for every 5 seconds while the page is open, and only then.
- "via Tailscale" is there when the address ends with `.ts.net`, or is a number of Tailscale. "Direct" and "Through a relay" come from Tailscale on this computer, and are asked for again every minute. A server writes its addresses itself, so these words are only about the one that answered.
- What waits for the user has its own line, such as "wants to run pnpm db:migrate, and 1 more". A command comes from the input of the tool, and never from the title that the agent gave it.
- **Open terminal** starts a shell in the home folder of that computer, beside the page. It goes on when the page closes, and ends with the app.
- When access for agents of another server waits for a yes, the question stands above every tab.

```ts
type Processes = {
  sessions: Record<string, number>   // the memory of each agent that runs, with everything that it started, in bytes
  ports: {
    port: number
    open: boolean                    // it listens not only for programs on that computer
    program: string                  // empty when it lets nobody look into it
    session: string | null           // whose agent started it
    own: boolean                     // it is ADE's server
  }[]                                // at most 200, and first those that others can reach
  more: boolean
}
```

ADE sees only the programs of its own user. What two programs share counts for both, so the memory can look larger than it is. On Linux this comes from `/proc`. On a Mac, `lsof` says it, and that isn't tested. A program that left its agent, such as one in the background with a new parent, has no session. Phones, and agents of other servers, can't ask for it.

**Waiting for you**, on the page with all servers, lists what waits for an answer, the oldest first, and says what it is: "wants to run pnpm db:migrate". **Review** opens that session.

**Add server** has two ways, because either computer can start:

- **Invite another computer:** the address at which the others reach this one, and then one line of text, with **Copy** and the time that is left. It waits until the other one has joined, and shows its name.
- **Use an invitation:** the line from the other computer, a name for this one, and the box "Let the app on … use this computer".

**Remove** first asks if you retire the computer or if it is lost, as [removing.md](removing.md) says. Then it says what is lost: sessions, chats and code that wasn't pushed are only on that computer. ADE's server keeps running there, alone.

## Checks

- Rust: a pass works on the door and not on the app's port, and the app's token works only on its own port. No pass without the switch, for a stranger, and after the removal. Turning the switch off ends an open WebSocket, a request that had begun, an idle connection, and later requests. It is saved later when the first try could not be saved, and then counts after a restart, without anybody trying again. No pass for a third server on the door. A request signed for one path works on no other one. A request with a wrong origin is refused. No path of the tools, the terminal or the speed test is open there.
- Client: two servers with the same session ids don't mix. One that never answers doesn't hold up the list. After 20 dropped connections, each event was applied once. One that sends nonsense is cut off, the others still draw, and it is not in the saved data. A removed one goes away, also when another one begins with the same digits, and when something fails while it goes.
- App suite `servers`, with three servers on one computer: one list, a session on each, one that stops and comes back, one that is slow, adding, removing, and the keys for the next session across servers.
- The speed targets for switching and typing, measured with three servers in the app.
