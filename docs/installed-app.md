# The installed app: contract

How ADE gets onto a computer without its source code, how it starts with the computer, and how it says that there is a newer one. It builds on [first-run.md](first-run.md), [settings.md](settings.md) and mockups [40](design/mockups/ade-40-settings.png) and [49](design/mockups/ade-49-about-and-updates.png).

## Status

Built on 2 January 2027 for Linux, and not published. The app suite `installed` unpacks the package into a folder and goes through all of this page with a pretend GitHub: the first run, the switch, a newer version, a second version over the first, and the session from before. `scripts/check-package.sh` does the same with a real installation in an Ubuntu 24.04 container on GitHub, as a user without special rights, and also looks at the sandbox and at removing it. A second agent looked for weaknesses on the same day. It found no way to more rights and no token in a wrong place, and nine smaller faults. All are fixed, and `installed-attacks` checks the ones that can be seen.

**Not tested yet:** a computer with a real desktop, such as logging in and the list of apps, Debian, a processor of ARM, the real page with releases, because there is none, and a Mac.

## Included

1. A package for Ubuntu and Debian, `ade_<version>_<processor>.deb`, with the server inside
2. **Start when you log in**
3. A note when there is a newer version, and a button that opens the page with it

## Not included

- **The app for a Mac.** It needs a Mac to build, sign and try. Nothing here is offered there before.
- **Publishing.** The script makes a file on this computer, and sends nothing. A release needs a yes of the owner.
- **Updating by itself.** ADE says that there is a newer version. Installing it stays with the user, because it needs the password of the computer.
- **Other Linux systems,** such as Fedora and Arch. From the source code it should run there, which isn't tested.

## The package

`scripts/package-linux.sh --version 0.1.0 [--out <folder>]` builds everything and makes the package. The server is built so that it doesn't name the folders of this computer. The script refuses a server that does, and files of a kind that it doesn't know. `--no-build --fast` is for tests: it takes what is there, and doesn't make the package small. On 2 January 2027 the package had 100 MB.

| Place | What is there |
| --- | --- |
| `/opt/ADE/` | Electron, with its licences. Its program is called `ade` |
| `/opt/ADE/chrome-sandbox` | Belongs to root and has the setuid bit. Chromium needs that for its sandbox where the system doesn't let a program make one itself, such as on Ubuntu 24.04 |
| `/opt/ADE/resources/app/` | The app, with the same folders as in the source code |
| `/opt/ADE/resources/bin/ade-daemon` | The server |
| `/opt/ADE/resources/app/build.json` | `{releases: "<owner>/<name>"}`: where to look for newer versions. From the address of `origin` when that is on github.com, otherwise it is left out, and ADE never looks |
| `/usr/bin/ade` | A link to the program |
| `/usr/share/applications/ade.desktop`, `/usr/share/icons/...` | For the list of apps |
| `/usr/share/doc/ade/copyright` | The licence of ADE, and the names, versions and licences of all parts of the server and the app, with their texts. A few Rust packages bring no text, and the file says so for each |

- The package needs the libraries of Electron, Git, and the version of glibc that the server was built with. The script reads it from the program.
- **No scripts run** when it is installed or removed. Everything is a file that `dpkg` puts there and takes away.
- **What the user has stays** when ADE is removed or a newer version comes: it is in `~/.config/ADE` and `~/ade/worktrees`. Deleting it is a step of its own. `~/.config/autostart/ade.desktop` stays, too, when the switch below was on. The desktop passes over it, because the program that it names is gone.
- **Removing it doesn't end an ADE that runs.** Quit it before.
- An ADE that was started from the source code keeps its data somewhere else, in `~/.config/@ade/desktop`. The two don't know each other.

**The window on Linux** has no frame of the system. Chromium draws the buttons of the window in the empty strip at the top, also for an ADE from the source code.

## One ADE for each user

A second start opens the window of the one that runs, and ends. So two servers never use the same data. When the one that runs is just ending, it starts ADE again after that.

## Start when you log in

A switch in **Settings > This computer**, off at first. Only in an installed app, and only where ADE knows how: on Linux, for now.

- It writes `~/.config/autostart/ade.desktop`, the standard place on a Linux desktop. Turning it off deletes that file. Nothing else is changed, and no password is needed.
- What counts is the file, and not a note of ADE. So the switch is right when another program turned it off, also with `Hidden=true` or `X-GNOME-Autostart-enabled=false`.
- At login, ADE starts **without showing a window**: the server runs, and with it schedules and what goes on after a restart. The page is loaded, but out of sight, because it knows what to notify you about. ADE in the list of apps shows the window.
- While the switch is on, **closing the window doesn't end ADE.** Otherwise the first closed window would stop the schedules until the next login. **Quit ADE** next to the switch ends it, and asks first when agents work.
- While it is off, closing the window ends ADE as before.
- A computer that [only controls others](first-run.md) has no such switch. When it stops running agents, the switch goes off.
- "When you log in" is exactly that. On a computer where nobody logs in to a desktop, use the [server](install.md), which starts with the computer.

## A newer version

- An installed ADE asks `https://api.github.com/repos/<releases>/releases/latest` a minute after its start, but at most once a day. When there is no answer, it tries again an hour later. The request has no account, and says nothing about the user or the computer, apart from the address that every request on the internet has. **Look for new versions** in **Settings > About and updates** turns that off. **Look now** asks at once.
- **Only the number of the version is taken from the answer.** It must look like `v1.2.3`. The page that **Get it** opens is put together by ADE from its own `build.json`. So an answer can't send the user somewhere else.
- A draft or a version for trying is no newer version. An older or the same one isn't either.
- When there is one, **Settings** in the left bar has a small dot, and the page says "ADE 0.2.0 is here. You have 0.1.0". Nothing opens by itself, and nothing is downloaded.
- When the package was replaced while ADE runs, the page says "ADE 0.2.0 is installed. Quit and open ADE to use it", and has **Quit ADE**. Until then, the old version goes on with its own page and its own server: it keeps both, so that parts of two versions never meet.
- No answer is no problem to shout about: the page says when ADE could look the last time.

## For the page

| In `window.ade` | |
| --- | --- |
| `installed(): Promise<Installed>` | What this page shows, and `null` for an ADE from the source code |
| `setAutostart(on: boolean): Promise<Installed>` | |
| `setLooking(on: boolean): Promise<Installed>` | Whether ADE looks for new versions |
| `lookNow(): Promise<Installed>` | Asks GitHub |
| `getVersion(): Promise<boolean>` | Opens the page with the newest version in the browser. Takes no address |
| `quit(): Promise<void>` | Like quitting in every other way: it asks when agents work |
| `onInstalled(listener)` | When something of it changed |

```ts
type Installed = {
  autostart: boolean | null   // null: not possible here
  looks: boolean | null       // null: no place to look
  newer: string | null        // a version that can be had
  waiting: string | null      // a version that is installed, and not yet running
  lookedAt: number | null     // the last answer
  failed: boolean             // the last try had no answer
} | null
```

## What this protects, and what it doesn't

- The package has no signature yet. Who installs it trusts the place where it came from. ADE itself never downloads or runs an update.
- An agent runs as the user, without a password. So it can't change `/opt/ADE`, unless this user can use `sudo` without a password. But it can write in `~/.config/autostart`, like every program of the user.
- GitHub sees that somebody at this address of the internet uses ADE.
