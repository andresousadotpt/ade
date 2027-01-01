# Backup and restore: contract

Step 4 of the [build order](README.md#build-order). It builds on [shared-settings.md](shared-settings.md), [server-variables.md](server-variables.md) and [servers.md](servers.md). The research is in [report 18](research/18-shared-configuration.md). Where this page differs, this page is right.

Every server has a copy of the shared settings, so a backup is only for the day when all of them are gone. It is optional. It is one encrypted file, which the user saves anywhere or ADE puts into a Git repository of the user. **24 words open it, and only the user has them.**

## Status

Built on 1 January 2027. Tested with real servers and a pretend `ssh` on one computer. Not tested: a real Git host, two real computers, and a Mac.

## Words

- **Kit:** 24 words, and the keys that come out of them. The words exist only in the page that shows them, and in what the user types.
- **This computer:** the one with the app. It makes the backups.

## Included

1. The page **Shared settings** in Servers: how far each copy is, and the backup
2. The kit: made, shown once, checked, and made again
3. A backup file
4. A Git repository that gets a new backup every day
5. Restoring on a new computer, from the file or the repository

## Not included

- **Sessions, chats and images, and code that isn't pushed.** They stay on their server.
- **Sign-ins of agents, connected phones, and the keys of the servers.** They are made again.
- **The list of agents of each server** (`agents.json`) and what the app remembers about its own window.
- **A way back without the words.**
- **Restoring over what is there.** What a server has already stays as it is.

The app says all of this where the backup is made.

## What is in it

| Part | Content |
| --- | --- |
| Settings | Everything that is [shared](shared-settings.md#what-is-shared), apart from machines, access, keys, kits and boxes |
| Servers | Names and addresses, so that the user knows what to install again |
| Variables of this computer | Name, value, kind, project and environment |
| Variables of other servers | The same, sealed by each of them for the kit |

Left out: a variable from a terminal that the user hasn't accepted, and one that can't be opened.

## The kit

The page makes 32 random bytes. The 24 words are these bytes in the list of [BIP 39](https://github.com/bitcoin/bips/blob/master/bip-0039.mediawiki) (English), with its checksum. From the bytes come, with HKDF-SHA256 and no salt:

| Key | `info` | For |
| --- | --- | --- |
| 32 bytes, as an `AGE-SECRET-KEY-PQ-1…` | `ade-backup-age-1` | Opens backups. Its public half, `age1pq1…`, goes to the server |
| 32 bytes, as an Ed25519 key | `ade-backup-sign-1` | Signs which computer may make backups for these words |

- **The server gets only the public half and the permit.** The words, the bytes and both secret keys never leave the page, and are in no state that is saved.
- **Checked:** after showing the words, the page asks for three of them, by their place. Only then the kit counts.
- **This computer signs its backups** with a key of its own, `backup.key` in the data folder. It is not the key of the machine in the group, because that one changes when it leaves a group.
- **The permit** is `{"computer": "<the public half of that key>"}`, signed over `ade-permit-1` and a new line. Without it, anyone who knows the public half of the kit could make a file that looks like a backup. A permit never ends: a computer that had one can make backups that open with these words, until the user makes new words. So the app shows the key of this computer at the recovery kit, and the key of a backup before it is restored. The user can compare the two.
- When `backup.key` is gone, ADE makes a new one, which the words never said yes to. Then no backup is made, and the page asks for the words again.
- Another computer needs a kit of its own, or a permit with the same words. So the page also takes words that the user has already.
- **A new kit** opens only new backups. Old files still need the old words.

### Variables of other servers

- A computer with a kit says it in the shared settings: `kit/<machine>` is `{recipient}`. It counts only when that machine said it itself.
- A server seals its variables for the kit of a machine **whose app may use it**, and for no other one. That machine can get the values anyway. So a hacked server can't collect the variables of the others with a kit of its own.
- It says them as `saved/<id>/<machine>`: `{sealed, kits: string[], rev: number}`. `kits` has the first 16 digits of the SHA-256 of each public half, and `rev` is the number of this change of the variable on its server. It counts only when that machine said it itself. `null` when the variable is gone. Somebody whom this computer believes can delete one while its server is off, and then it is gone from new backups, too. When any computer has a kit, a server says this about each of its variables. What nobody gets has an empty `sealed` and no `kits`, so a computer knows what it is missing.
- At most 4 kits for each server, the newest ones.
- Like the other boxes, these don't go along when a machine leaves the group.
- A variable counts as one of a server when that server said so itself, or a machine that this computer believes. What another member says about it is worth nothing. A server that is hacked or offline can leave something out of its own part.
- What is missing is said in the app, in one sentence for all servers: "Not in the backup: 2 variables of hetzner-1. A server has to let this computer use it, and be connected once." It names at most 5, so that made-up machines can't hide the others. A name with other letters than English ones, or that two servers have, comes with the start of the key. A server that was not connected since the kit was made can have variables that nobody told this computer about. The app names those servers.
- **Removed servers:** a server is out of new backups when it left, or when this computer or one that it believes removed it. When somebody else removed it, its variables stay, with everything that it ever said, because the one that removes a machine also says how much of it counts. The same goes for servers that came in only through it. The app names them, and the user can leave them out.
- **Another group:** when this computer was removed, it has nothing of the others any more. So when the last backup in the repository has variables of other servers, and this computer is in another group now, that backup stays until the user chooses **Save now**.

## The file

`ade-backup-1 <first 16 digits of the SHA-256 of the public half>`, a new line, and then a text that is sealed with `age` for the public half. Opened, it is JSON:

```ts
type File = { permit: Signed; backup: Signed }              // backup: signed by this computer over "ade-backup-1\n" + body
type Backup = {                                             // the body of backup
  computer: string; name: string; at: number                // who made it, and when
  settings: { item: string; content: string }[]              // the content is JSON, as text
  servers: { id: string; name: string; addresses: string[] }[]   // the others
  variables: { id: string; name: string; kind: "plain" | "secret"; project: string | null; environment: Environment | null; value: string }[]
  boxes: { server: string; sealed: string }[]               // the id of the server. Each box opens with the kit
}
```

- **A file that was changed or cut** doesn't open. The page says which of these it is: not a backup, made for other words, changed or cut, or made by a newer ADE.
- A file has at most 12 MB of this computer, 4 MB of settings as they are in the file, and 8 MB of the others together.
- **The room of the others** is split evenly, and what one doesn't need goes to the rest. A machine, and everyone who came into the group only through it, share one part, also when the machine is gone. When this computer, or one that it believes, adds a machine again to keep it while it removes the one that brought it in, that add says `again: true`, and nothing changes about the shares. So servers that a hacked one made up take only its part. An honest server that came in only through a hacked one shares that part, and can lose by it. What doesn't fit counts as missing.
- **Settings that don't fit** are counted, and the page says so. There is room for 1,000. Those of machines that this computer believes come first, and then the small ones.
- **The name of a server** is the one that it gave itself, or that a machine gave it that this computer believes.
- **A file that somebody else made** for the same public half has no right permit, and is refused.
- An old backup is a right one. So the page shows when and where it was made, before anything is restored.

## The repository

- The user gives the address of a repository that `git` on this computer can push to without asking anything. ADE takes `https://`, `ssh://`, `user@host:path` and a folder, and no address with a password in it. So a path can't have an @. A folder has to be a repository without working files (`git init --bare`). ADE writes into it itself, so that nothing that is set there runs. It refuses a folder that is a link or has links in it, because Git would write where they lead. It looks before it writes, so this doesn't help against somebody who changes the folder at that moment. It keeps the real place of the folder, so a link above it can't lead somewhere else later.
- The file is `ade-backup-<first 8 digits of the key that signs>.age`, so several computers can use one repository. Other files there stay as they are.
- ADE gets only the last commit, adds one on top, and pushes. It never forces a push, never checks files out, and doesn't follow a host that sends it on to another address.
- It saves when the repository is set, then every day when something changed, and with **Save now**. When nothing changed, it looks every day whether its last file is still there, and saves it again when it is not. After an error it tries again after an hour, and the page says what was wrong.
- The commits are by "ADE", with the time in UTC.
- The old versions stay in the history of the repository. ADE gets only the last one. To open an older one, take its file out with Git by hand, and choose it as a file.

## Restoring

1. The user chooses a file, or gives the address of a repository.
2. The user types the 24 words. The page says which one is not in the list, or that the order is wrong.
3. The page shows when and where it was made, with the key that signed it, and what is in it: settings, variables by server, and the servers to install again. Two servers with the same name have the start of their keys beside it.
4. **Only the variables of the computer that made the backup come back on their own.** For each other server there is a tick, off at first, with its key, the names of its variables, and the values of those that are not secret. That server wrote them itself and chose its name, and agents here would get them. Of a value with more than 400 characters the page shows the start and the end, and how many are missing.
5. For each project, the user can say where it is on this computer now. At first it is the old folder.
6. The page opens everything, and gives it to the server of this computer. The words stay in the page.

- **What is there already stays:** a setting that the group has, and a variable with the same name, project and environment.
- A variable that was on several servers comes once. When it had different values, the one of the computer that made the backup wins, and the page says so. When only other servers had it, the user chooses, and sees the values. When one of the servers that the user ticked had it as a secret, the page shows no value, and it comes back as a secret.
- All of these variables go to this computer, and nobody knows how old their values are. From there, the user can give them to other servers.
- The same words go on for new backups of this computer, unless the user says no. When it has a kit already, that one stays.
- What this ADE can't read, doesn't know or has no room for is left out, and the page says so. It stops nothing else. Settings come back one by one, in the order of the backup, and at most 1,000. Their content is text until the server signs it, so a strange one can't stop the others.
- The variables are saved first, and then the settings. If the disk fails in between, restore again: what is there stays.

## For the app

Only on the desktop's own port. Not for phones, and not with a pass.

| Request | Answer |
| --- | --- |
| `GET /backup` | `State` |
| `POST /backup/kit` | `{recipient, signer, permit}`. `400` when the permit isn't for this computer |
| `POST /backup/kit/remove` | Ends it, and the repository too |
| `POST /backup/file` | The file, as bytes. `409` without a kit |
| `POST /backup/repository` | `{url: string \| null}`. Saves a first backup, and answers with `State`. `400` with `{error}` when that doesn't work, and nothing is changed |
| `POST /backup/save` | Saves to the repository now. `State` |
| `POST /backup/fetch` | `{url}` answers `{files: {name, data}[], more: number}`, in Base64: the small ones first, at most 16 files and 48 MB together. `more` is how many others there are |
| `POST /backup/restore` | `{settings, variables}` answers `{settings: number, variables: number, kept: {settings: number, variables: string[]}, refused: {…}}`. `refused` has what this ADE doesn't know or doesn't take. It checks the rest first, and then saves all of it or none |

```ts
type State = {
  computer: string                                           // the key that the permit is for
  kit: { at: number; works: boolean } | null                 // works: the words said yes to the key that is here
  has: { settings: number; variables: number; others: number }
  leftOut: number                                            // settings without room
  removed: boolean                                           // somebody removed this computer from its group
  missing: { machine: string; count: number }[]
  former: { machine: string; name: string }[]                // not in the group any more, and still in the backup
  fileAt: number | null                                      // when ADE made a file. It doesn't know whether it was kept
  repository: { url: string; savedAt: number | null; problem: string | null; waits: boolean } | null   // waits: until the user chooses Save now
}
```

## What this protects, and what it doesn't

- **Whoever has a file or the repository** sees how large it is, when it was made, the first digits of the key that signed it, and a print of the public key. In the repository they also see that ADE made it. Nothing else, without the words.
- **Whoever has the words and a file** has all your variables. Keep them apart.
- **Whoever controls this computer** can read what goes into the backup, because it can read it anyway. It can't read the words later, because they are not on it. While the page shows them, a program that can see the screen can read them.
- **Whoever can write to the repository** can delete backups, or put back an old one. They can't make one that opens, unless they have the signing key of a computer with a permit.
- **A hacked server** can put wrong values into its own part of the backup, and the user decides about that part when they restore it. It can also change shared settings, as in the group, and those come back. It can call itself like another server, which is why its key is beside the tick. It can make the backup say that something of its own is missing, and it can use up its own share of the room.
- **Old values** stay in the history of the group, sealed for the kit, and in old files. Replace a value where it came from when the words are lost to somebody.
- The user's `git` and its settings do the sending. What its hosts log about you is theirs.

## Checks

- An empty data folder gets everything back: from a file, and from a local repository.
- Refused, each with its words: every byte of a file changed in turn, a file cut at many places, other words, a file by another computer without a permit, a newer version.
- A search in the file and in every object of the repository finds no name, value, setting or address.
- A kit of a machine that may not use a server gets nothing of it.
- App suite `backup`: the kit with its check, a file, a repository, restoring in a second app with an empty folder.
