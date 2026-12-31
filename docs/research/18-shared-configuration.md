# Shared configuration: losing any machine without losing your setup

> **Changed later:** ordinary secrets such as `DATABASE_URL` are now shared, encrypted for the machines you choose. "Never copied" still applies to sign-ins. See [19](19-environment-and-secrets.md).
>
> **Decided later:** any server can change shared settings, not only trusted devices. Backup is optional: an encrypted file or a Git repository. The [plan](../README.md) has the current decisions.

Research date: 31 December 2026. Scope: one user, 2 to 5 machines, one daemon on each, joined by Tailscale.

**How to read this.** Linked statements come from the linked source. **[Inference]** marks my own reasoning. The design is a proposal. Nothing was built or measured. Gaps are in [Not verified](#not-verified).

## Summary

**Recommendation: every machine keeps a full copy of the configuration, and every change is signed by a device you trust. There is no leader.**

- **Copies.** Each daemon stores all shared settings in its own SQLite database. When two daemons meet, each takes the newer version of every item. Any one can rebuild the rest.
- **Signatures.** You make changes in the app, and your device signs them. Daemons check, store and pass them on. They cannot write changes themselves. The VPS therefore holds a copy but can't alter it for others.
- **Owners.** A job that must run in one place names its machine. You move it by hand. Nothing takes over silently.
- **Sign-ins and tokens are never shared.** You sign in again on a new machine.
- **A recovery kit and one encrypted backup file** cover the day when every machine is gone.

**Your three ideas**

| Idea | Verdict |
| --- | --- |
| **Leader election** | **Poor fit.** It needs more than half of the machines awake. With two machines, one sleeping Mac stops every change. It also trusts all members, including a hacked VPS |
| **Git repository as the source of truth** | **Good backup, poor live store.** It gives history and an outside copy. As the live store it adds merge conflicts, a login on each machine, and a dependency on the host |
| **Configuration shared between servers** | **Yes.** This is the right base. It needs signatures, or a hacked VPS could give itself more access |

**Why no leader is needed [Inference].** Leader election settles arguments between many writers. Here the only writer is you. Two clashing edits will be rare, and the app can keep both and ask.

## 1. What to share

Three groups: **share** (a copy everywhere), **local** (stays on its machine), **back up** (one extra copy, not used live). The choices are **[Inference]**.

| Data | Group | Changes | If two edits clash | If lost |
| --- | --- | --- | --- | --- |
| **Server list**: ID, name, addresses, role | Share | Rarely | Keep the later one, show the other | Serious. Apps can't find machines |
| **Links and their permissions** | Share, enforced by the target | Rarely | **The stricter one wins** until you choose | Annoying, but safe: no link means no access |
| **Setups** | Share | Weekly | Later one, other kept | Real work lost |
| **Schedules**: plan and owner | Share | Weekly | Later one, other kept. Owner: see section 3 | Real work lost |
| **Connected-app definitions**: address, command, allowed tools | Share, without tokens | Monthly | Later one, other kept | Minor |
| **Agent settings of the ADE**: default model, effort, limits | Share, with exceptions per machine | Monthly | Later one | Minor |
| **Project list**: repository address, name, icon | Share. Folder path is per machine | Weekly | Later one | Minor. The code is in Git |
| **UI preferences** | Share theme and shortcuts. Window sizes stay local | Often at first | Later one | Trivial |
| **"Always allow" rules** | Local | Daily | None | Good to lose. A new machine should ask again |
| **Usage ledger** | Back up | Every call | None. One writer per ledger | Yearly summary gets a hole |
| **Session history** | Back up | Constantly | None. One writer per log | Matters somewhat, see section 7 |
| **Worktrees** | Local | Constantly | Not applicable | **Can hurt most.** Unpushed code is gone |
| **Secrets, tokens, sign-ins** | Local, never copied | Weeks | Not applicable | Sign in again |
| **Device keys**: public half | Share | Rarely | Removal wins | Serious |
| **Device keys**: private half | Never leaves the device | Never | Not applicable | Make a new one |

Three details:

- **"Always allow" exists twice.** Agents save their own rules, and ACP can't list them ([report 07](07-chat-protocol.md)). The ADE has only its approvals of checks, tied to one machine and one exact file.
- **Everything shared is readable on every machine, the VPS included.** Setups must not hold secrets.
- **It is small.** 300 items of 2 KB with 20 old versions each make about 12 MB **[Inference]**. Two daemons can simply compare lists of versions when they connect.

## 2. The mechanisms compared

| | Works with one machine awake | Survives losing any machine | Hacked VPS | Work for you | Verdict |
| --- | --- | --- | --- | --- | --- |
| **(a) Leader election** (Raft) | Reads of an old copy only. No changes | One at a time, if the rest are awake | Can change everything | High | **No** |
| **(b) Full copies, signed changes** | Yes | Yes | Can read it and withhold news, not change it | Medium | **Yes** |
| (b2) Full copies with a merge library (CRDT) | Yes | Yes | Can change everything, unless you add signatures | Medium to high | Not needed |
| **(c) Git, hosted** | Reads yes. Shared changes need the host | Yes | Depends on push rights and signature checks | Medium | **Backup only** |
| **(d) One primary, others copy** | Only if it is the primary | Yes, after you name a new primary | Safe if the VPS is never primary | Low | Fallback plan |
| **(e) File sync** (Syncthing) | Yes | Yes | Can change every file it shares | Low | No |

### (a) Leader election, in detail

Raft groups choose a leader and accept a change once a [majority has stored it](https://etcd.io/docs/v3.6/faq/). This is what happens when you start with three machines:

| Situation | Reading | Changing |
| --- | --- | --- |
| 3 awake | Works | Works |
| 1 asleep | Works | Works. If the leader slept, [changes wait during a new election](https://etcd.io/docs/v3.6/op-guide/failures/) |
| 2 asleep | Only a local, possibly old copy. rqlite offers this as level ["None"](https://rqlite.io/docs/api/read-consistency/); its normal reads need the leader | **Stops** until one returns |
| 1 removed properly, 2 left | Works while both are awake | **Stops when either one sleeps**, because the majority of 2 is 2 |
| 2 removed properly, 1 left | Works | Works, with no second copy. Each removal must happen [while a majority is up](https://rqlite.io/docs/clustering/general-guidelines/) |
| 2 lost at once | Local old copy | **Stuck.** The survivor can't even remove them. You must [repair it by hand, and may lose data](https://rqlite.io/docs/clustering/general-guidelines/#recovering-a-cluster-that-has-permanently-lost-quorum) |

A fourth machine does not help: it raises the majority to 3 and [tolerates no more failures](https://etcd.io/docs/v3.6/faq/).

So "remove literally any PC" is true only for one machine at a time, with the others awake. Raft is also built for [failures that are not hostile](https://raft.github.io/raft.pdf), so a hacked member could simply send valid changes **[Inference]**.

### (b) Full copies

Three ways to decide which version wins:

- **By clock, last edit wins.** Simple, but a machine with a wrong clock can win every time. Hybrid clocks reduce this: the Rust crate [`uhlc`](https://docs.rs/uhlc/latest/uhlc/struct.HLCBuilder.html) by default refuses times more than 500 ms off.
- **By CRDT**, a data type that merges by itself. Good for shared text, but most designs [can't cope with dishonest members](https://martin.kleppmann.com/2022/04/05/bft-crdt-papoc.html).
- **By version chain.** Each change names the version it replaces. A change that follows another one wins. Two changes to the same version are a real clash, and the app can see it. **Choose this [Inference].**

A change could look like this:

```text
item       schedule/7f3a
version    12, replaces <fingerprint of version 11>
signed by  This Mac, its change number 214
content    { name, setup, project, when, owner, owner number }
signature
```

**Clash rules [Inference].** For links and devices, removal beats change and less access beats more. For everything else the later time wins. The loser stays in the history with **Use this one**. A deleted item leaves a small marker, so a machine that was away for months can't bring it back.

### (c) Git

**For:** history, readable changes and an outside copy. Git can also [check signatures against a list of allowed keys](https://git-scm.com/docs/git-config#Documentation/git-config.txt-gpgsshallowedSignersFile).

**Against as the live store:** Git [stops when it can't resolve a conflict](https://git-scm.com/docs/git-merge), and a daemon at night has nobody to ask. Each machine needs access to the host. Copying between daemons with [`git bundle`](https://git-scm.com/docs/git-bundle) removes the host, but leaves the merges, and each automatic merge would need a signature too. You would build section (b) anyway, inside Git **[Inference]**. GitOps tools avoid this by going one way: Argo CD can [overwrite live changes](https://argo-cd.readthedocs.io/en/stable/user-guide/auto_sync/) with the repository's version.

### (d) One primary

The simplest alternative: your daily Mac mini is the primary, and the others hold copies. You can't change settings while it is off, and you must name a new primary if it dies. Choose it if signed copies prove too much work.

[Litestream](https://github.com/benbjohnson/litestream) copies a SQLite database elsewhere, [slightly behind the write](https://litestream.io/tips/). It suits backups. LiteFS is out: Fly says it is [not able to provide support](https://fly.io/docs/litefs/), and electing a primary [needs Consul](https://fly.io/docs/litefs/how-it-works/), another server.

### (e) File sync

Syncthing keeps both files on a clash and [renames the older one](https://docs.syncthing.net/users/syncing.html#conflicting-changes). Its own FAQ says it is [not a great backup application](https://docs.syncthing.net/users/faq.html), because deletions spread. Never sync a live SQLite file: a copy taken during a write [can be corrupt](https://www.sqlite.org/howtocorrupt.html).

### Maintenance, licences and Rust

From release pages, licence files and crates.io.

| Project | Latest release | Licence | Rust |
| --- | --- | --- | --- |
| [openraft](https://crates.io/crates/openraft) | 0.10.2, 30 Nov 2026. [Now called stable](https://github.com/databendlabs/openraft) | MIT or Apache-2.0 | Yes |
| [etcd](https://github.com/etcd-io/etcd/releases) | 3.7.5, 16 Dec 2026 | Apache-2.0 | Go, separate server |
| [rqlite](https://github.com/rqlite/rqlite/releases) | 10.11.2, 30 Dec 2026 | MIT | Go, separate server |
| [dqlite](https://github.com/canonical/dqlite/releases) | 1.18.8, 24 Nov 2026 | [LGPL-3.0 with a linking exception](https://github.com/canonical/dqlite/blob/main/LICENSE) | C library |
| [Automerge](https://crates.io/crates/automerge) | 0.13.0, 18 Dec 2026 | MIT | Yes, but its [Rust interface is low level and thinly documented](https://github.com/automerge/automerge#rust) |
| [Loro](https://crates.io/crates/loro) | 1.21.4, 29 Dec 2026 | MIT | Yes |
| [Yjs, as `yrs`](https://crates.io/crates/yrs) | 0.28.2, 19 Nov 2026 | MIT | Yes |
| [cr-sqlite](https://github.com/vlcn-io/cr-sqlite/releases) | **0.16.3, January 2024.** One later commit seen, August 2026 | MIT | SQLite extension |
| [Litestream](https://github.com/benbjohnson/litestream/releases) | 0.5.21, 15 Dec 2026 | Apache-2.0 | Go, separate program |
| [LiteFS](https://github.com/superfly/litefs/releases) | 0.5.14, April 2025 | Apache-2.0 | Go |
| [Syncthing](https://github.com/syncthing/syncthing/releases) | 2.2 series, December 2026 | MPL-2.0 | Go, separate program |

The recommended design needs only SQLite and a signature library.

### What comparable tools teach

| Tool | Lesson |
| --- | --- |
| **iCloud Keychain** | Closest model. Each device has its own key, an existing device [vouches for a new one](https://support.apple.com/guide/security/secure-keychain-syncing-sec0a319b35f/web), and no list can be changed without a member's private key |
| **Tailscale's tailnet lock** | Signed changes in a chain, each naming the one before. If two compete, [a stronger key wins, then removal beats adding](https://tailscale.com/docs/concepts/tailnet-lock-whitepaper). Copy both rules |
| **1Password, Home Assistant, k3s** | A copy is useless without its key. So give the user a kit ([1Password](https://support.1password.com/secret-key-security/), [Home Assistant](https://www.home-assistant.io/more-info/backup-emergency-kit/)), and test restoring with it ([k3s](https://docs.k3s.io/datastore/backup-restore) needs its server token) |
| **VS Code, chezmoi** | Some settings [belong to one machine](https://code.visualstudio.com/docs/configure/settings-sync) and stay out, or go in [a small local file](https://www.chezmoi.io/user-guide/manage-machine-to-machine-differences/) |
| **Syncthing** | Two machines that may both add devices keep ["re-introducing" a removed one](https://docs.syncthing.net/users/introducer.html). So removal needs a permanent marker |
| **T3 Code** | No shared copy. "All environments" [changes connected machines only, and "Mixed" means they disagree](https://github.com/pingdotgg/t3code/blob/7a6d7015ab560d122a567ca6b53b49a93483e0ce/docs/user/project-settings.md). You want to avoid this drift |
| **OpenCode** | Its source has one "home" key that [every paired machine trusts and that is never replaced](https://github.com/anomalyco/opencode/blob/a90d7121ba3a903317386641cd76447a3810ca51/packages/core/src/machine/identity.ts). The home machine is then special |

## 3. Jobs that need exactly one machine

**An owner per job is enough.** Most jobs already have one, because the thing itself is in one place.

| Job | Owner | If the owner is away |
| --- | --- | --- |
| Desktop or simulator queue, a session and its branch | The machine that has it | It waits |
| Phone notification for a request | The machine that holds the request | It is sent on return |
| "build-01 is offline" alert | Any trusted machine | Two may notice. Give both alerts the same ID: Apple can [merge notifications that share one](https://developer.apple.com/documentation/usernotifications/sending-notification-requests-to-apns) |
| **A schedule** | The machine named in it | Runs are missed, and the app says so |

**Schedules.** The owner stores each run under schedule and planned time, so a restart can't run it twice. An **owner number** goes up by one on each move.

- **Move while both are online:** the old machine confirms that it stopped, then the new one starts.
- **Move while the old one is offline:** the app warns: "build-01 may still run this until it hears from us."
- When the old machine reconnects, it sees the higher number and stops.

**Can it run twice?** Yes, if you move it while the old owner is running but out of sight. From outside, "asleep" and "cut off" look the same. With two machines, no rule prevents both a missed run and a double run **[Inference]**. A lock with a time limit doesn't fully solve it either, because [a paused machine can wake up and act after its lock has ended](https://martin.kleppmann.com/2016/02/08/how-to-do-distributed-locking.html).

So decide by harm **[Inference]**:

| Kind of schedule | Rule |
| --- | --- |
| Only looks, such as "new failures on main" | A double run costs some usage. Later, it may name a backup machine that starts after two missed runs |
| Changes something, such as opening a pull request | Manual move only. Put the planned time in the branch name, and check whether it exists first |
| Can't be undone, such as a release | Don't schedule it |

## 4. Security

### What a hacked VPS can do

| Attack | Result with this design |
| --- | --- |
| Give itself "Full access" to a Mac | **Refused.** The change has no trusted signature |
| Add a device, or change a setup so that a Mac runs its command | Refused |
| Send an old, once valid version | Refused by a machine that has a newer one |
| Hide new changes from others | Works only against machines that talk to nobody else |
| Read the shared configuration | **Works.** Names, addresses, instructions and project list are visible |
| Use what its link already allows | **Works.** A link that allows builds gives it that Mac's account ([report 14](14-cross-machine-use-cases.md)) |
| Use its own tokens and repositories | Works, until you revoke them |

The last three matter most in practice. **Links from the VPS to a Mac should stay at "Ask first".** Restrict its network too: Tailscale [lets all devices reach each other by default](https://tailscale.com/docs/features/access-control/acls). Allow the VPS only the ADE's port on the Macs.

### Who may change what

Each machine has a role, set when you add it:

| Role | Example | Rights |
| --- | --- | --- |
| **Trusted** | Your daily Mac mini, later the phone and laptop | Signs changes |
| **Helper** | VPS, second Mac mini | Holds a full copy, passes it on, reports its own state. Signs no settings |

The app signs, not the daemon. So a phone connected only to the VPS can still change a setting safely.

Two kinds of change **[Inference]**:

- **Looks**: names, order, theme. Signed quietly.
- **Power**: links, devices, roles, setups, schedules, app definitions, and anything else that can start a command. **Each save needs your fingerprint, face or password.** These changes are rare enough for that.

### The weak point: agents run as you

An agent on your daily Mac runs as the same user as the daemon. Two rules follow:

1. **The approval key must not be a file.** Keep it in the Mac's Secure Enclave, so that each use asks for a fingerprint or password. An open-source tool, [age-plugin-se](https://github.com/remko/age-plugin-se), already does this for encryption keys, with "biometry or passcode" as its default. The agent then can't sign by itself. The confirmation must show the actual change.
2. **Each machine enforces its own permissions, and an agent there can undo that.** It could edit the daemon's database on that same machine. Signatures protect the *other* machines. Only a separate system user for agents fixes the rest ([report 04](04-remote-servers.md)).

An agent may *propose* a settings change. It appears as a card and waits for you.

### Two more protections

- **Local ceiling.** Each machine keeps one setting that is never shared: the most that it accepts from each helper. Default: "Ask first". Even a wrong signed change can't go above it.
- **Old news.** A cut-off Mac doesn't learn that a link was removed. If it has compared notes with no trusted device for 30 days, it lowers all incoming links to "Ask first". Software updaters use expiry dates against this [freeze attack](https://theupdateframework.github.io/specification/latest/).

**Going back on purpose** is a new signed change with the old content. History is never rewritten.

**Phone web app.** A passkey can sign too. Its scope can be [the parent domain](https://www.w3.org/TR/webauthn-3/#rp-id), and `ts.net` is on the [public suffix list](https://publicsuffix.org/list/public_suffix_list.dat). One passkey could then serve all your machines **[Inference]**. But a page served by the VPS could show one thing and have you sign another. So accept approvals only from pages served by a Mac. The signature [includes the page's address](https://www.w3.org/TR/webauthn-3/#dictdef-collectedclientdata), so daemons can check that.

## 5. Secrets

**Sign in again on each machine. Share only the definition of the connection.**

| Secret | Why not copy it |
| --- | --- |
| **OAuth sign-ins** (Linear, Notion and others) | Many services replace the refresh token at each use. If an old one appears, the service [assumes theft and cancels the live one](https://www.rfc-editor.org/rfc/rfc9700.html#section-4.14.2). Two machines with one copy would break each other. Notion says the same about [parallel refreshes](https://developers.notion.com/guides/mcp/build-mcp-client) |
| **Codex sign-in** | OpenAI allows a stored `auth.json` only if [one machine or one job at a time uses that copy](https://learn.chatgpt.com/docs/auth/ci-cd-auth) |
| **Claude sign-in** | Kept in the [Keychain on a Mac and in a file on Linux](https://code.claude.com/docs/en/authentication#credential-management). For a server, [`claude setup-token`](https://code.claude.com/docs/en/authentication#generate-a-long-lived-token) makes a one-year token. Make one per machine. The ADE must not handle claude.ai logins itself ([report 04](04-remote-servers.md)) |
| **API keys and access tokens** | Could be copied, but one key per machine lets you revoke only the lost one |

- **A checklist instead of a copy.** "mac-mini still needs: Claude, GitHub, Linear", with a button for each.
- **A list of what each machine had**, names only. After a loss, you know what to revoke. Only trusted machines receive it.
- **1Password references** such as `op://Work/linear/key` can be shared, because they are not the secret. [T3 Code uses them](https://github.com/pingdotgg/t3code/blob/7a6d7015ab560d122a567ca6b53b49a93483e0ce/docs/user/secrets.md).

**One exception: web notifications.** A push subscription can be [tied to one sender key](https://www.rfc-editor.org/rfc/rfc8292.html#section-4). A web app with one subscription would then need the same sender key on every daemon that notifies you **[Inference]**. A thief could send false alerts with it, but approve nothing. Send it encrypted to each machine, and replace it when a machine is lost.

## 6. Lifecycle

| Event | What happens |
| --- | --- |
| **First machine** | Creates the group and this Mac's approval key. Shows the **recovery kit** once: 24 words, the group's fingerprint, and where the backup is. It is never stored, or an agent could read it |
| **Add a machine** | SSH installs the daemon, as planned. The daemon makes its own key. The app reads the key over SSH and you approve it as Helper or Trusted. The new machine copies everything |
| **Rename** | Only a label. The machine's identity is its key, so links and schedules keep working |
| **Offline for weeks** | It works alone, then catches up. Its schedules keep running. Tailscale sign-ins [expire after 180 days by default](https://tailscale.com/docs/features/access-control/key-expiry), so turn expiry off for servers |
| **Remove on purpose** | The app lists what lives only there: schedules, unpushed work, sessions. You move or drop each one. Then a signed removal goes out |
| **Brand new machine** | Install, join Tailscale, approve from any trusted device. Without one, type the 24 words. Then sign in to agents and apps |
| **All lost at once** | Install, open the backup file, type the 24 words. Settings return. Sign-ins, sessions and unpushed work do not |

**Lost machine, in this order**

1. Remove it in Tailscale. It [loses its connections immediately](https://tailscale.com/docs/features/access-control/device-management/how-to/remove).
2. Sign its removal in the ADE. This matters because a removed device [may be able to join the tailnet again](https://tailscale.com/docs/features/access-control/device-management/how-to/remove) without your approval.
3. Revoke its sign-ins, from the list in section 5.
4. Give its schedules a new owner.

If the lost machine was *trusted*, the removal also says "accept its changes up to number 214", and later ones are refused. The recovery kit outranks every device, in case a thief tries to remove you first **[Inference]**.

**If you lose the kit and every trusted device,** the helpers still have the settings, but nobody can sign. You must log in to each machine and reset its trust. Until the phone can approve, the kit is essential.

**How an app finds another daemon.** Every app saves the server list and tries all addresses at once. If none answers, you type one Tailscale name.

**The phone web app is the exception.** Its icon opens one address, and may fail if that Mac is gone. First version: add two icons, one per Mac. [Tailscale Services](https://tailscale.com/docs/features/tailscale-services) can put one name in front of several machines, but each host must use a tag instead of your user identity.

**The backup.** After each change, a trusted Mac writes one encrypted file with all settings. Rust has a maintained [`age`](https://crates.io/crates/age) library for this. Put it in a private Git repository or a synced folder.

## 7. Session history

**Cheap option: one other Mac keeps a read-only copy.** Apps already ask for "every event after number N" in the plan ([report 15](15-multiplatform-and-speed.md)). A daemon can do the same.

- The VPS copies to a Mac. The two Macs copy to each other. **Never copy a Mac's sessions to the VPS.**
- Copies can be read and searched, but not resumed. The agent's own state was on the lost machine.
- **Rough size [Inference], not measured:** 10 sessions a day at 1 to 5 MB make 2.5 to 12.5 GB a year, perhaps a fifth of that when compressed. Screenshots add about 1 GB. Measure this in the first prototype.

**Unpushed code matters more.** The Git snapshot from [report 14](14-cross-machine-use-cases.md) can also be sent to the other Mac when a session pauses.

Leave both out of the first version. Later, copy the usage ledger with them.

## 8. Smallest first version

| Step | Build | Done when |
| --- | --- | --- |
| 1 | Settings as signed, versioned items, **even with one machine**. Approval key and recovery kit | A changed byte is refused |
| 2 | Encrypted backup file and restore | An empty machine is restored from file and kit |
| 3 | Second machine: roles, full copy, server list, "in sync" state | You switch either machine off and lose nothing |
| 4 | Setups, projects, app definitions, preferences. Clash card | Random edits on 4 simulated machines always end the same |
| 5 | Links with local ceiling. Remove and lost flows | A test daemon that lies can't raise its own access |
| 6 | Schedules with owner number and move | A cut-off old owner stops after it reconnects |
| 7 | Phone as second trusted device | You approve a new machine with the daily Mac switched off |
| 8 | Copies of sessions, ledger and unpushed code | |

Step 1 comes early because adding signatures later means converting all data. Steps 1 to 3 belong in stages 2 and 3 of the plan.

**Leave out:** elections, automatic takeover, merge libraries, live Git sync, shared secrets, different rights per setting.

**Test first:** the password prompt for the approval key from an Electron app on a Mac mini, without a paid Apple account and without a Touch ID keyboard.

## 9. Mockup briefs

Both 1440x900. Left rail 48, settings list 264, content 720 wide, detail panel 408. `This Mac` is the daily Mac mini, `build-01` is the VPS.

### Screen 1. Machines: one is behind

**Header:** "Machines" · button **Add machine**

**Status band, grey, not red:** "Your settings are on 3 machines. mac-mini is 4 changes behind and will catch up when it wakes."

| Row | Second line | Right side |
| --- | --- | --- |
| "This Mac" | "Trusted · can change settings" | Green dot, "Up to date" |
| "build-01" | "Helper · Ubuntu 24.04 · keeps a copy" | Green dot, "Up to date · 12 s ago" |
| "mac-mini" | "Helper · macOS · asleep" | Grey dot, "4 changes behind · seen 2 days ago" |

**Section "If everything is lost"**

- "Backup file · saved today 14:02" · **Test restore**
- "Recovery kit · made 3 January · not stored here" · **Make a new kit**

**Section "Changed in two places", amber, 1 item**

- "Setup *Test watcher* was edited on This Mac and on your phone. Using the phone's version from 13:40."
- **Compare** · **Use This Mac's version** · **Keep**

**Detail panel, mac-mini selected**

- "Waiting for it": "Link build-01 → mac-mini set to Ask first", "3 more"
- Amber note: "Until it wakes, mac-mini still uses the old link setting."
- **Rename** · **Remove machine…**

**States to draw:** one machine only ("Your settings are only on this Mac. Add a machine or save a backup"); refused change, red ("build-01 sent a change that no trusted device signed. It was refused." · **Show it**).

### Screen 2. Remove or lose a machine

**Sheet, 720 wide.** Title: "Remove build-01". Two choices first:

- "I'm retiring it. It is still online"
- "It is lost, stolen or broken into" (chosen)

**Line under the title:** "Your settings are safe. Copies are on This Mac and mac-mini."

| Step | Text | Action |
| --- | --- | --- |
| 1 | "Cut its network. Remove build-01 in Tailscale." | **Open Tailscale**, then "Done" |
| 2 | "Stop trusting it. Removes 2 links and its key on all your machines." | **Confirm with password** |
| 3 | "Revoke its sign-ins: Claude, Codex, GitHub, Linear" | A link and a tick box for each |
| 4 | "3 schedules ran there" | Menu per schedule: **mac-mini**, This Mac, Pause |

**Box "What is gone", neutral:** "2 sessions with work that was not pushed: *Rate limits* (3 files), *Fix webhook* (1 commit). 41 session logs: a copy is on mac-mini."

**Amber note at step 4:** "If build-01 is still running somewhere, it may run these once more until you finish step 3."

**Footer:** "You can close this and continue later." · **Finish**

**States to draw:** the machine is trusted ("This can approve changes. Confirm on another trusted device or enter your recovery kit"); mac-mini asleep ("mac-mini will learn this when it wakes"); finished ("build-01 is removed. 1 sign-in left to revoke: Linear").

## Not verified

- **Nothing was built.** The merge, removal and expiry rules are my design. They need tests, and ideally a security review.
- **Approval key from Electron** on a Mac, without a paid developer account. It probably needs a small native helper.
- **One passkey for all machines** follows from the standard and the suffix list. I did not test it on an iPhone, or in a Home Screen web app.
- **Home Screen web apps on iPhone:** several push senders, and starting when the server is gone.
- **Refresh token rules** of each app. I read only the standard and Notion's guide.
- **Session sizes** are guesses.
- **Raft behaviour** comes from documentation. I ran no cluster.
- **Tailscale plan limits** for Services. I did not check them.

## Conflicts with earlier reports

| Report | It says | Now |
| --- | --- | --- |
| [17](17-bots.md) | Store setups on the machine that runs them | Share setups. Still check for missing apps before each start |
| [14](14-cross-machine-use-cases.md) | Do not report signed-in accounts to linked machines | Kept. The sign-in list goes to trusted machines, never to agents or helpers |
| [16](16-phone-app.md) | Signing key in the iPhone's Secure Enclave. One push key per server | True for the later native app. The web version needs a passkey, and probably one shared push key |
| [Plan](../README.md) | Asks if you use the Mac mini yourself | You use one daily. It is the trusted machine. The second one is a helper |

## Sources and versions

Links are inline, and web pages were read on 31 December 2026. Source code: T3 Code at `7a6d701`, OpenCode at `a90d712`, both read only in part.
