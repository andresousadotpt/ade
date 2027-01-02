# Shared settings

Contract for settings that every server can change. Step 4 of the [build order](README.md#build-order). The research is in [report 18](research/18-shared-configuration.md). Where this page differs, this page is right.

Every server keeps a full copy. There is no main server. Each change is signed by the server that made it. Any server can be deleted, and the others keep every setting that had reached them.

## Status

Built on 1 January 2027, and tested on Linux with several servers on one computer. Not tested: a Mac, two real computers, and a connection that something else carries.

## Words

- **Machine:** a computer with ADE's server on it. It is known by its public key.
- **Group:** the machines that share settings. A computer alone has a group of one.
- **Item:** one setting, such as `setting/theme`.
- **Change:** a new content for one item, signed by a machine. Changes are never edited. They are only deleted when a split history makes them worthless, see below.
- **State:** what follows from all changes. Machines that have copied with each other have the same state, also when one machine of the group signs wrong things on purpose. The limits below are the exception: past them, each machine keeps what came first. While they still copy, two machines can differ for a short time.

## Included

1. A key for each machine, and a signed list of machines
2. Signed changes, and a rule for two changes at the same time
3. A door for other machines, with its own port, and copying between machines
4. Joining with an invitation, leaving, and removing a machine
5. Access waits for a yes on the machine that would be opened up

The app uses it for its [list of servers](servers.md). What each shared setting is, and how the app shows two changes at the same time, is in [settings.md](settings.md).

## Not included

- **Variables and secrets in the open.** Everything shared can be read on every machine of the group. So variables are only in it as boxes, each sealed for one machine. See [server-variables.md](server-variables.md).
- **Sign-ins of agents.** They are never copied.
- **Sessions, chats and code.**
- **https between machines.** The door speaks http on `127.0.0.1`. Something else has to carry it to the other machine, such as Tailscale or an SSH tunnel, and both encrypt it. ADE starts neither of them.

## What is shared

| Item | Content | Two changes at the same time |
| --- | --- | --- |
| `machine/<id>` | `{name, addresses: string[]}`, or `{removed: true}` | Removal wins, always. Of two names, the later one wins |
| `access/<target>/<from>` | `{level, projects}`. What agents on the machine `from` may do on `target`, see [links.md](links.md#what-a-link-allows) | Less access wins |
| `setting/<name>` | Any JSON. A setting that the user chose to share | The later one wins. The other is kept |
| `setup/<id>` | A way to start a session, see [setups.md](setups.md#what-is-in-it) | The later one wins |
| `key/<machine>`, `variable/<id>/<machine>` | Variables, see [server-variables.md](server-variables.md#the-items) | Who may say it counts first, and then the later one |
| Anything else | Any JSON. A machine that doesn't know a kind keeps it and passes it on | The later one wins. The other is kept |

- The name of an item has 1 to 200 characters out of `a-z A-Z 0-9 . _ - /`.
- The content is at most 64 KB, and 4 KB for a machine. `null` deletes an item. For `access`, a deleted item is the same as `none`.
- Settings that don't affect other machines stay on their machine, unless the user chooses to share one.

## A change

```ts
type Signed = { body: string; signature: string }   // the signature is hexadecimal, over "ade-change-1\n" + body

// The body is this as JSON. The text is signed as it is, so nobody has to write it again in the same way.
type Change = {
  group: string                    // "" in the first change of the group
  machine: string                  // who made and signed it: the public key, 64 hexadecimal digits
  number: number                   // 1, 2, 3 for each machine, without a gap
  previous: string                 // SHA-256 of the body before it, by the same machine. "" in the first one
  seen: Record<string, number>     // the last number that it knew of each other machine
  at: number                       // the clock of that machine
  item: string
  content: unknown                 // null deletes it
}
```

Keys and signatures are Ed25519.

- **The first change of a group** is `machine/<own id>` by the first machine, with an empty `group`. The SHA-256 of its body is the id of the group. Every other change names that id, so a change can't be moved to another group.
- **A machine keeps a change** only when: the signature fits, the group is right, somebody added the machine that signed it, the number is the next one of that machine, `previous` fits, and `seen` isn't lower than in the change before. No number is higher than 20,000. What the change says about *other* machines is no reason to refuse it. If it were, two machines could keep different changes for ever.
- **An old change that is sent again** has a number that is known already. Nothing happens.
- **Two different changes with one number**, which both follow the one before, mean that the key was copied, or that an old copy of the data folder came back. This is a split history. Every machine keeps the two as the proof, gives them to the others, and deletes what came after them. No setting of that machine counts from this number on, and the app says so. It has to leave, and join again with a new key. The machines that it added and removed stay added and removed.
- The first change of the group can't be split. Another one with number 1 by the first machine is refused.
- At most 20,000 changes and 16 MB of one machine, 64 MB of all together, and 64 machines that were ever added. A removed one counts, too. Who was added, who was removed and the proofs of split histories are kept on top of that, also past the limit. A change of a machine is at most 10 KB with everything around it, so that is at most about 50 MB more, and only when many machines are hacked or made up. Inviting stops at 48, because several machines can invite at the same time. At a limit, a machine takes no more of that kind, and says so to the others. Everything else goes on.

## What follows from the changes

`seen` says what a machine knew. So for two changes of one item, there are two cases:

- **One knew the other.** The one that knew more replaces it.
- **Neither knew the other.** They are a clash. The table above says who wins. "Later" goes by the clocks of the two machines, and a wrong clock can win. With the same time, the larger id wins. The ones that lost are kept in the state until someone changes the item again.

Nobody can have seen a change that there isn't yet. So a number in `seen` that is higher than the last change of that machine is worth nothing, unless its history is split. When two changes say that they knew each other, one of them lies. Then the one of a machine that was removed loses, and otherwise they are a clash. So a hacked machine can win with a false number and a false clock, and it can come back once when the other one gets to that number. The next change of someone else replaces it. After the hacked machine is removed, it can't come back while the other one is in the group. If that one is removed later, too, both are believed the same again, and the false one can win. Setting it once more ends that.

**Who is in the group:**

- The machine of the first change, and each machine that a machine of the group added.
- **A removal counts for good**, whoever made it. A removed key can't come back. The computer can join again with a new key.
- That is also true when the one that made it is removed itself, before or after. If a removal could end, a stolen computer could come back by removing the one that removed it. The price: **two machines that remove each other are both out**, and one hacked machine can remove all others, as long as they don't know that it was removed.
- A removal also says how much of the removed machine still counts: everything up to the number that the one who removed it had `seen`. Later settings of it, and machines that it added later, count nowhere, also when somebody has them already.
- A machine that was only added by one that is removed stays, when the one that removed it knew of that. But someone with the key of the removed machine could sign another history without it. So before ADE removes a machine, it adds those machines once more in its own name: all that nobody else stands for, also those that only stand for each other.
- A machine can't add itself. So one that only came in through the lost part of a split history can't remove the machine with that history: it would be out, too. ADE refuses that, and says that another computer has to do it. When there is no other one, leave the group.
- A removed machine still has its copy and its key. It can read what it had.

**Name and addresses of a machine:**

- Any machine can change the name of another one.
- Only the machine itself says to all where it is. Until it has said something, the one that added it does. Otherwise one hacked machine could put itself between all others.
- The user can give another address for another machine. It counts on this computer alone, and is not shared. The app shows the address that this computer uses.

## Access waits for a yes

- Each machine keeps, for itself, the most that its user allowed for each other machine. This is not shared. It starts with `none`.
- When someone gives less in the shared item, its own yes drops, too, in the same write to the disk. More needs a new yes. That is also true when less and more come together in one copy.
- What counts on a machine is the lower one of the two: the shared `access` item, and this.
- When the shared item gives more, it waits. The app of that machine asks. **Less access counts at once.**
- A change that the user makes in the app of the machine that is opened up counts as the yes. So does setting the same level again there.

The [links between servers](links.md) use it.

## The door for machines

Off without `--machine-port`. It listens on `127.0.0.1` only, like every door. It has no request of the app's door or the phone's. Requests with an `Origin` are refused, because no web page has anything to do here.

| Request | Answer |
| --- | --- |
| `POST /machine/challenge` | `{machine: string, challenge: string}`. The challenge is random, works once, and for 60 seconds |
| `POST /machine/sync` | `Sync`, and `Reply`. Changes go both ways |
| `POST /machine/join` | `Join`, and `Reply`. An invitation is used. See below |

The last two are signed. The body is JSON, and it is signed as it is. The headers say who signed it: `ade-machine` is the id, and `ade-signature` is over `ade-request-1`, the path and the body, with a new line between them. So a request works on one path only. In an answer, it is over `ade-answer-1`, a new line and the body.

```ts
type Sync = { to: string; challenge: string; nonce: string; group: string; offer: Offer; full: string[]; changes: Signed[] }
type Join = { to: string; from: string; challenge: string; nonce: string; name: string; addresses: string[] }   // and the header ade-proof
type Reply = {
  to: string; nonce: string                              // who asked, and the nonce of that request
  group: string; offer: Offer; full: string[]
  changes: Signed[]; more: boolean                       // more: not everything fitted
  removed_by: string | null                              // the one that asked was removed, by the machine with this name. Then the rest is empty
}
type Offer = {
  have: Record<string, [number: number, sha256: string][]>
  splits: Record<string, number>                         // from which number on nothing counts
  added: Record<string, Record<string, [number: number, sha256: string]>>   // who was added, by whom, with which change
  removed: Record<string, [number: number, sha256: string]>   // who was removed, and how much of it counts
}
```

- The one that asks signs the challenge and the id of the other one. So a copy of a request works nowhere.
- Each request has a random text of its own, the `nonce`, and the answer signs it back. So a copy of an old answer is worth nothing, also for someone who sends an old challenge before it.
- `from` is the id of the one that wants to join, and has to be the one that signed the request. So nobody on the way can put their own name to an invitation.
- Someone on the way can still read what goes through, when nothing encrypts it. See "Not included".
- Only a machine of the group gets an answer. Everybody else gets `403`. One that was removed gets only the name of who removed it.
- One that was removed can say one thing: that it removed the machine that removed it. Nothing of it is kept, also not this. But the one that hears it then removes that machine itself, in its own name, as if its user had done it. Then both are out. So a computer that removed a stolen one, and was then removed by it, can still warn the others. The stolen one can get around that: it adds a machine that doesn't exist, and that one signs the removal. Then the warning isn't heard.
- At 50 connections, a new one ends the oldest one of a machine that has more than 4, or else the oldest of a stranger. Each one is a stranger until its first answer.
- The first request of a copy has no changes in it. So nothing is given to another computer that has the address now.
- `have` is the last number of each machine with the SHA-256 of that change, then a few before it, further and further back. The other side gives what follows the last one that both have. With two histories, that shows where they part. Each side gives what the other one is missing, at most 1 MB at a time: first who was added, then who was removed, then the rest. Of the machines in `full`, the sender takes no more, and gets nothing more.
- Each change is checked by itself. Who passed it on doesn't matter.
- A machine copies with each other one after a change, when it starts, and every 30 seconds. One that doesn't answer never holds up the others. An answer has 10 seconds. After an answer that is wrong, or when the other one doesn't take a change, the pause is one minute, and doubles up to ten.
- Addresses are `http://` with a name or a number and a port. ADE follows no redirect.

### Joining

1. In the app of a machine of the group, the user makes an **invitation**: one line of text with the addresses of that machine, its id, and a random secret of 32 bytes. It works once, and for 10 minutes. A new one replaces the old one.
2. On the new machine, the user gives this line to the app.
3. The new machine asks with its own id, its name, its addresses, and a proof that it knows the secret: `HMAC-SHA256(secret, "ade-join-1\n" + the body of the request)`. It signs the request, too. The secret is never sent.
4. The other one adds it with a signed change, and answers with all changes. The new machine checks that the answer is signed by the id in the invitation. Then it says itself what it is called and where it is.

- A wrong proof doesn't use it up. Nobody can guess 32 random bytes, and a limit would let a stranger destroy invitations.
- After a restart of the server, the invitation is gone.
- A computer that is alone can join. Its own settings go along, when the group has no such item yet. One that is in a group with others must leave it first.

### Leaving, and removing a machine

- **Remove:** any machine can remove any other. What was only on that machine is gone with it: sessions, chats, and code that wasn't pushed. What the app asks before that, and what else to cut off, is in [removing.md](removing.md).
- **Leave:** the machine removes itself, and tells the others if they answer. It first makes a new key and is alone again, with a copy of the settings. Only then it tells the others. So this computer doesn't go back to the old key after a crash. A copy of the old key is worth nothing to the others, once they know.
- One machine can sign at most 16 MB. When the group has more settings than that, those that don't fit are left out, and the log of the server says how many.
- A machine learns that it was removed when it reaches one of the others. Then it does the same, and says who removed it. It keeps its copy.

## For the app

Only on the desktop's port. Not for phones.

| Request | Answer |
| --- | --- |
| `GET /shared` | `Shared` |
| `POST /shared/items` | `{item, content}`, and the answer is `{ok: true, at}`, with the time of the version that counts now. `400` with `{error}` for a wrong one. `machine/…` only takes the name and addresses of machines that are in the group. For another machine, the addresses stay on this computer |
| `POST /shared/invite` | `{invitation: string, expiresAt: number}`. `409` without a door |
| `POST /shared/join` | `{invitation, name}`. `400` with `{error}` |
| `POST /shared/remove` | `{machine}` |
| `POST /shared/leave` | `{}` |

```ts
type Shared = {
  me: string
  machines: { id: string; name: string; addresses: string[]; lastSeen: number | null; lastChange: number | null; missing: number | null; behind?: string[] | null; problem: string | null }[]
  items: { item: string; content: unknown; by: string; at: number; others: { content: unknown; by: string; at: number }[] }[]
  waiting: { from: string; level: "ask" | "allow"; now: "none" | "ask"; by: string }[]
  door: number | null           // the port for other machines
  removedBy: string | null      // the name of the machine that removed this one from its last group
}
```

`missing` is how many changes that machine doesn't have yet, as far as this one knows. `behind` has the names of these items, at most 100. `{type: "shared"}` on the WebSocket tells desktop apps to ask again.

## What this protects, and what it doesn't

- **A hacked machine of the group** can read everything shared, and can change every setting, because every server can. It can't change what another machine signed, and can't open another machine for itself: that waits for a yes there. Versions that lost a clash are kept until the next change, and the app shows who made a change. It can change a setting again and again, until someone removes it.
- **It can add or remove machines**, also all of them. A machine that it removed keeps its copy, is alone, and can start a new group. Each one says who removed it.
- **It can give any address for itself**, also the address of another program or of a computer that passes everything on. The others then connect to it and send it requests of ADE. Before something there has signed an answer with the right key, they get the id of the group, the ids of its machines, and the numbers and prints of changes.
- **It can fill the others**, up to the limits above: 16 MB for itself, and 64 MB and a bit more with machines that don't exist. At the limits, others can't make changes either, and can't remove it. Then each one has to leave, and make a new group.
- **It can hold back news** from machines that talk to nobody else. With more than ten machines that don't exist, it can also use up the connections of a door, so that others have to wait.
- **Agents run as the same user as the server.** An agent can read the key of its own machine, and sign in its name. Then the rules for a hacked machine count.
- **A removed machine** still knows what it knew. A machine that was off since then doesn't know about the removal. Until it hears from another one, it gives its news to the removed machine, takes its changes, and believes it when it says "you were removed". Its settings don't count any more once the removal is known. What it removed in that time stays removed.
- **Someone with the key of a removed machine** can sign that it removed the one that removed it. The others believe that, so that one is out, too, and has to join again. It can't name a third machine. But the one that believes it removes with what it knows. A machine that the removed one invited a moment ago, and that it hasn't heard of yet, is out, too.
- **Any removal by a machine that was off for long** does the same: what the removed machine did since then counts nowhere, and machines that it invited since then have to join again.
- **The key of a machine that left** signs nothing that counts, on machines that know that it left. But ADE doesn't add the machines once more that the one that left had invited. Someone with its old key can give another history to a machine that was off since then. When that one comes back, those invited machines are out, and have to join again. To be safe from that, rename those machines in the app of another one: that adds them once more.

## Where it is kept

- `machine.key` in the data folder, mode 0600: the private key. It never leaves the machine, and is in no log, no answer and no backup.
- The changes, the group, and the local yes for access are in the database.
- When the key and the database don't belong together, such as after one of them was lost or copied, the server makes a new key, and is alone. It keeps the settings that the database has. Otherwise its numbers could start again.
- A change is on the disk before another machine or the app hears of it. What it takes away from the local yes is saved together with it.

## Checks

- Made-up changes in a random order on 4 machines, with random cuts, always end in the same state.
- The same with one hacked machine among four: several histories, false numbers in `seen`, added and removed machines. The three honest ones always end in the same state, and a restart brings back the same one. 400 orders in each run of the tests. And 300 more with a hacked machine and three that it made up, which sign for each other, and once 20,000 others.
- Three servers on one computer, each with its own folder: changes while one is off, then all are the same. Any one is deleted, and the other two have every setting.
- Refused: a changed byte, a signature by another key, a number that is known, a gap, a change of another group, a change by a removed machine after its last number, a request with an old challenge, a second use of an invitation, a request by a machine that isn't in the group, and one with an `Origin`.
- A machine that gives itself more access waits for the yes of the other one. Access that was taken away waits for a new one, also when both come together.
- Attacks with a real server on the other side: someone on the way with another name for an invitation, old answers, wrong answers all the time, another first change of the group, wrong addresses for others, more machines and larger histories than fit, a stolen computer that removes the others after it was removed, a data folder from before an invitation, the key of a machine that left, a setting that says to know the future, answers that never end, and one machine with 50 connections.
