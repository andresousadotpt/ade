# Installing a server over SSH: contract

Step 4 of the [build order](README.md#build-order). It builds on [servers.md](servers.md) and [shared-settings.md](shared-settings.md). The research is in [report 04](research/04-remote-servers.md). Where this page differs, this page is right.

The app puts ADE's server on another computer, over the user's own `ssh`. After that, the app talks to it directly. **SSH never carries what agents write.**

## Status

Built on 1 January 2027. Tested on Linux with a pretend `ssh`, `systemctl`, `launchctl` and `tailscale`, and on GitHub in an Ubuntu 24.04 container with its own SSH server and systemd. Not tested: a real Mac, a real Tailscale network, and two computers with different processors.

## Included

1. A script that installs, updates and removes the server on Ubuntu and macOS
2. **Add server**, **Install over SSH**: looks at the computer first and changes nothing, shows each step with its exact command, and connects
3. Finding computers on the tailnet
4. **Update** for a server that is older than the app, and **Uninstall**

## Not included

- **Carrying the port.** The server listens on `127.0.0.1`. ADE shows the command of Tailscale that makes it reachable, and never runs it.
- **Installing Tailscale, Git or agents.**
- **Passwords.** `ssh` has to work without asking: with a key, an agent that holds it, or Tailscale SSH. ADE says what to do when it doesn't.
- **Downloading.** The app sends the server program that it has itself. There is no release to download yet.

## The script

`crates/ade-daemon/src/install/install.sh`, for a plain `sh`. It is part of the server program, and a copy of it stays on the other computer.

| Command | What it does |
| --- | --- |
| `look [<text>]` | Prints what is there. A server that is installed signs the text, which shows who it is. Changes nothing |
| `install <sha256>` | Checks `~/.local/share/ade/new`, puts it in place, and writes the service. Doesn't start it |
| `start` | Starts the service, and waits until the server answers. When an updated one doesn't, the one before it comes back |
| `stop` | Stops the service |
| `remove` | Stops the service, and deletes it, the program and its data. When the server doesn't stop, or `~/.local/share/ade` or its `data` is a link, nothing is deleted, and it says so. The key and the program go last, so it can run again after an error. `remove --keep-data` leaves the data |

**What it puts on the computer.** Everything is in the home folder of the user that `ssh` signs in as:

| Path | Content |
| --- | --- |
| `~/.local/share/ade/bin/ade-daemon` | The server. The one before it stays as `ade-daemon.old` until the next start worked |
| `~/.local/share/ade/install.sh` | This script |
| `~/.local/share/ade/data` | The database, and the key of this machine |
| `~/.config/systemd/user/ade.service` | On Linux: the service |
| `~/Library/LaunchAgents/dev.ade.server.plist` | On a Mac: the service |
| `~/ade/worktrees` | Separate copies of projects. Made by the server when it needs it, and never deleted by the script |

- **Nothing runs as root.** When `ssh` signs in as root, `look` says so, and nothing is installed. The service belongs to the user. On Linux it has to go on without a sign-in, and the system allows that for the own user with `loginctl enable-linger`. On a system that refuses it, the script stops, says why, and prints the one command for an administrator. It doesn't run `sudo` itself.
- The service starts again 3 seconds after a crash, and when the computer starts. On a Mac, that is when the user signs in.
- `PATH` of the service is the one of the user's sign-in shell, so that agents and Git are found.
- `~/.local/share/ade/data/agents.json` says which agents there are, as in [real-agent.md](real-agent.md#agents). Without the file, the server runs without agents.
- `--service` is how the service starts the server: nobody gets the token of the app's port, because there is no app. The only way in is the door for machines, with a pass. See [servers.md](servers.md#how-an-app-gets-in).

## Steps of the app

Each step is one command of `ssh`. The app shows the command as it is run, its state, and what it printed. Text from the other computer is shown as plain text.

1. **Look:** `ssh … hetzner-1 sh -s look <random text>`, with the script on its input. The app then shows the system, free space, Git, and what it will do. **Nothing was changed yet.** The user presses **Install**.
2. **Send:** two files go to `~/.local/share/ade`, through the input of `cat`: the script, and the program. The program has to fit the system and the processor of that computer.
3. **Install:** `sh .local/share/ade/install.sh install <sha256>`.
4. **Join:** the new server gets the group of this one. See below.
5. **Start:** `sh .local/share/ade/install.sh start`.
6. **Connect:** this server asks the other one directly, at its address. Until it answers, the app shows the address and the command that carries the port, and tries again every 2 seconds. SSH ended after the step before.

At the end, **Set up agents** shows the agents of the new server. They have their own sign-ins, so each one that you want to use there needs one. Agents that only your other servers have are there with **Install**. The same step comes after an invitation.

Nothing is undone when a step fails. The app says which one, and **Try again** starts at the first step. All steps can be done again.

### Joining without an invitation

Nobody has to reach anybody for it, because `ssh` carries it, and both ends trust that connection already. The server program does it on the data folder, before the service runs:

- `ade-daemon join-card --data <folder> --question <text>` prints `{id, name, group, alone, question}`, signed with the key of that machine. It makes the key when there is none. This server takes a new random question each time, and checks the signature first. So a computer can't say that it is another one.
- This server adds that id to its group, with the name and the address that the user chose. It refuses its own id, and a server of the group that says it is in no group.
- `ade-daemon join-group --data <folder>` reads `{from, address, name, changes}` from its input. It checks every signature, takes the group, and **lets the app on the computer `from` use it**, because that user can sign in there anyway. Nobody else gets in, and the new computer doesn't get into this one.
- A server that is in this group already stays as it is. One that is in another group with others is refused: it has to leave that one first.

### `ssh`

- The program is the user's own, with the user's settings, keys and known computers. ADE reads none of them.
- What the user can type: a name of the settings, `user@host`, or a command such as `ssh -p 2222 user@host`. Of the options, only `-p`, `-l`, `-i` and `-J` are taken.
- ADE adds: no questions (`BatchMode`), no forwarding of ports, keys or screens, 15 seconds for connecting, and one connection for all steps. It ends after **Start**, after a step that fails, and when the dialog closes.
- **An unknown or changed host key stops it.** ADE never accepts one, whatever the settings of the user say (`StrictHostKeyChecking`, `VerifyHostKeyDNS`, `NoHostAuthenticationForLocalhost`). It says to connect once in a terminal, and to compare the fingerprint. A changed key gets its own words.
- **Computers in between (`-J`, `ProxyJump`) are different.** `ssh` starts itself again for them, and that one follows only the settings of the user. It can't ask anything, so without such a setting an unknown key stops it, too. With `accept-new` or `no` in the settings, it is accepted.

## The tailnet

`tailscale status --json` runs on this computer when the user opens **Install over SSH**, and when the page of a server that is reached through Tailscale opens. ADE reads the names, the systems, who is online, who lets people in with Tailscale SSH, and whether the way there is direct. It changes nothing.

| State | The app shows |
| --- | --- |
| Not installed, signed out, or stopped | That, and the field for an SSH host |
| Running | The computers with Linux or macOS. One that is offline can't be chosen |

The address of a computer on the tailnet is its full name there, with the port of the server: `http://hetzner-1.example.ts.net:41830`.

## Updates

- A server says its version in `GET /about`. When the one of the app is higher, the page of the server has **Update**.
- **Update and Uninstall** go only to the server of that page. It has to sign the random text of **Look** with its key. Otherwise the app says that another server is there, and changes nothing.
- An update is the same steps, without joining. The server stops in between, so turns that run there are cut off. They [go on](chat.md#after-a-restart) when it starts again. Sessions, chats and waiting messages are saved. The app says how many are running before it starts.
- A server that was installed by hand, or by another computer, needs the SSH host once. This computer keeps it. It is not shared, and apps of other computers don't get it.
- **Uninstall** deletes the server, its service and its data there, and then takes it out of the group. Projects, separate copies and the sign-ins of agents stay. **Remove** only takes it out of the group.

## For the app

Only on the desktop's port. Not for phones, and not on the door for machines: an app that may use this server doesn't get the user's `ssh` through it.

| Request | Answer |
| --- | --- |
| `GET /tailnet` | `Tailnet` |
| `POST /installs` | `{host, machine?}`. Starts looking, and answers with `Install`. `400` with `{error}` for a host that can't be one. `machine` is the id of a server that is in the group already |
| `GET /installs/:id` | `Install`. The app asks every half second while the dialog is open |
| `POST /installs/:id/go` | `{task: "install" \| "update" \| "remove", name?, address?}`. `409` when it isn't ready for it |
| `POST /installs/:id/stop` | Ends the running command, and forgets it |

```ts
type Tailnet = {
  state: "missing" | "signed-out" | "stopped" | "ready" | "unknown"
  // Without this one. `ssh`: it offers Tailscale SSH. `direct`: true without a relay, false through one, null when nothing went there lately
  machines: { name: string; address: string; system: string; online: boolean; ssh: boolean; direct: boolean | null }[]
}
type Install = {
  id: string
  host: string
  state: "looking" | "looked" | "working" | "reaching" | "done" | "failed"
  found: Found | null
  steps: { title: string; command: string; state: "runs" | "done" | "failed"; output: string }[]   // output: at most 16 KB
  problem: string | null
  machine: string | null      // the id of the new server
  address: string | null
}
type Found = {
  system: string              // "Ubuntu 24.04, x64"
  free: number                // bytes
  git: string | null          // "2.43.0"
  version: string | null      // of ADE, when it is there
  tailnet: string | null      // its name there
  size: number | null         // of the program that fits. null: this app has none
  problem: string | null      // why it can't be installed there
}
```

## Server programs

The app has the program for its own system. Others are in the folder `servers` next to it, or in `ADE_SERVERS`, with names such as `ade-daemon-linux-x64`, `ade-daemon-linux-arm64` and `ade-daemon-macos-arm64`. For a computer without a fitting one, the app says so and changes nothing.

## What this protects, and what it doesn't

- The other computer can send any text back. It is never run, and never markup.
- The program is checked with its SHA-256 on the other side, so half a copy is never started.
- Who controls the other computer gets the shared settings, like every member of the group. Nothing of this computer is opened.
- The page of the app can ask for an installation on any host that `ssh` reaches. So whoever controls the page can also do that. That is no more than the terminals of the app can do.

## Checks

- With a pretend `ssh` that runs each command here with another home folder, and a pretend `systemctl` and `launchctl`: install, install again, update, an update that doesn't start, removal, and each error of `ssh` with its words.
- With a pretend `tailscale`: not installed, signed out, stopped, one offline, several computers, wrong JSON.
- App suite `install`, with the same pretend computer: choosing it in the list, an unknown host key, installing, carrying the port, a session there, **Update** with that session, **Uninstall**.
- `scripts/check-install.sh`, in an Ubuntu container with its own SSH server and systemd, on GitHub for each push: the words of the real `ssh`, install, connect, a crash, a restart of the computer without a sign-in, an update with a saved session, removal. No file is left, and the server never ran as root.
