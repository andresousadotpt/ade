# Variables on several servers

Contract for choosing the servers of each variable. It adds to [variables.md](variables.md), [shared-settings.md](shared-settings.md) and [servers.md](servers.md). What those pages say still counts, unless this page says otherwise. The reasons are in [report 19](research/19-environment-and-secrets.md).

The user types a value once and ticks the servers that get it. The app seals it for each of them, before it leaves the app. Every server of the group keeps the sealed copies of all others, and can open only its own.

## Status

Built on 1 January 2027. Tested with three real servers on one computer, and with a pretend agent. Not tested: two real computers, and a Mac. A second agent looked for ways in, three times, and what it found is fixed or said below.

## Words

- **Box:** the value of one variable for one server, sealed with [`age`](https://age-encryption.org) for the key of that server. The name, the kind, the project and the environment are in the box, too.
- **Holder:** a server that has a variable, so it can open it.

## Included

1. Ticks for the servers of a new variable, of a new value, and of an import. Another value for one server
2. Adding a server to a variable, and taking one away
3. One page for the variables of all servers
4. The list **Replace these**, after a server is removed from the group

## Not included

- **A way back when all holders are gone.** That is the [backup](backup.md).
- **Answers on a card in a chat, and a key that was found in a message.** They go to the server of that session, over the connection that the app has with it. They aren't sealed on the way. Tailscale or SSH encrypts that connection.
- **Hiding how much there is.** See "What others can see".

## The items

They are [shared settings](shared-settings.md#what-is-shared) like all others: signed, and copied to every server.

| Item | Content | What counts |
| --- | --- | --- |
| `key/<machine>` | `{recipient: string}`. The public half of its key for variables, `age1pq1…` | Only what that machine itself said. Otherwise a hacked one could put its own key there |
| `variable/<id>/<machine>` | `{sealed: string; label?: string; since?: number}`: the box in Base64, the label that it should have, sealed like it, and how old the value is when it isn't a new one. `null` takes the variable away from that server | On that machine, only what it said itself, or a machine whose app may use it. See [who may use a server](servers.md#who-may-use-a-server) |

- So a machine of the group that may not use a server can't give it a variable, replace one, or take one away. What it signs for another one is kept, and has no effect, neither there nor in the app of a computer that it may not use.
- What was taken stays, also when the one who gave it may not use the server any more. An older change never comes back because of that.
- A machine says its key when it is in a group with others. When its key is lost, it makes a new one and says that.
- These items don't go along when a machine leaves the group or joins another one. Its variables stay with it.

## What is in a box

One line of JSON, a new line, and the value. It is the same text that the [store](variables.md#the-store) keeps, so the server can store the box as it is.

```ts
type Label = { id: string; name: string; kind: "plain" | "secret"; project: string | null; environment: Environment | null }
```

- `project` is the key of the project **on that server**, because a folder has another path on each of them.
- `id` is the same on all servers, also when they have different values.

## On the server that gets one

It looks after each change of the shared settings, after each change of its own variables, and when it starts.

- **A new box for it:** it opens the box, compares the label with the one that the page sealed beside it, and checks the name and the value with the rules for all variables. Then it stores it. A variable of its own with the same name, project and environment is replaced, because the user just typed the new one. A secret is never replaced by a plain one.
- **An id that is here already** keeps its name, its project and its environment. Otherwise someone who knows the ids could make the user lose another variable.
- **What it can't open or may not take** is left out, and the log of the server says so, without the name. The app then shows that this server doesn't have it.
- **`null`:** it deletes the variable.
- **Its own variables** that no box has yet, such as one from a card in a chat, get a box that it signs itself. So others have a locked copy, and know after a loss that something was there. One from a terminal that the user hasn't accepted gets none.
- When both changed, the later one wins, by the clocks of the two. A time in the future counts as the moment when the server took it. One that the user hasn't accepted never wins.
- A server that is alone does none of this.

## For the app

Not for phones. An app with a pass can use only the second one: this server signs what it gets with the first one, so the app could reach servers that it may not use.

| Request | Answer |
| --- | --- |
| `POST /shared/variables` | `{boxes: {id, machine, sealed: string \| null, label?: string, since?: number}[]}`, 1 to 1,000, all or none. This server signs them. `400` for an id that can't be one, a box that isn't one, or a machine that isn't in the group. `null` also works for a machine that was removed |
| `POST /variables/:id/seal` | `{for: {machine: string; project: string \| null}[]}` answers `{boxes}`. A holder opens the variable, and seals it for others. It uses only keys that those machines said themselves, out of its own copy of the group. At most 64, each once. `400` with `{error}` when it can't be opened, or came from a terminal and isn't accepted |

`Shared` gets more:

```ts
machines: { …; recipient: string | null }[]                       // null: it has to be updated first
variables: { id; machine; at: number; since: number | null; claimed: boolean }[]   // every box that counts, also of removed machines. No names
removed: { id: string; name: string; at: number }[]               // machines that were removed and still have boxes here
```

These say only what this computer can believe: what each machine says about itself, what the user said here, and what machines said whose app may use this computer. What anyone else signs is left out.

- `claimed`: only that machine itself says that it has the variable, and it wasn't the first one that said this id, or the user took the variable away from it. Everyone in the group knows the ids, so a hacked server could say one and wait for the next value.
- `since`: how old the value is. `null`: as new as its box. `0`: nobody knows, because only that machine says it. Each server keeps the age of its values, `valueAt` in `GET /variables`, and says it in the boxes that it signs itself. So an old value stays old when its server leaves the group and comes back.
- A removed machine keeps every box that it had when it was removed. Its own `null` doesn't change that, and nothing that is signed later does. Only when a second history of that machine turns up, what it signed itself goes away, because nobody knows which one is right. Boxes that other machines signed for it stay. The time of the removal is the one that this computer signed, if it did. Only a `null` from this computer ends it, or from a machine whose app may use this one.

## What the page doesn't believe

- **Who claims a variable** gets no tick for the next value, and a warning: "Only this server itself says that it has this." Its name and its project for the variable don't count for the others. Nothing is believed when no box says it either. **An honest server can look like that, too:** one that got the variable from another computer that is gone or whose app may not use this one, that came into the group with a variable that was there, that has one from a terminal, or that another member speaks about on purpose. Then the user ticks it once, and from then on it is known.
- **Another name, project or environment for one id** is a row of its own. A new value goes under a new id when a server has something else under the old one.
- **What a holder sealed** goes on only when it is exactly what the page asked for: this id, these servers, one box for each. The page can't look into a box. So it seals the label that it asked for beside it, and the server that gets both compares them. The value itself can be wrong, so the page says which server it comes from.
- **Two servers with one name** show the start of their keys. So does a name with letters that aren't plain English ones, because those can look the same.

## In the app, step by step

- **With one server**, everything is as before.
- **The page Environment** shows the variables of all servers in one list: "Secret for acme-api, staging. On hetzner-1 and mac-mini". A variable is one row when its id is the same. The projects above it are those of all servers, by name. Recent use says on which server it was.
- A server that is off can't say its names, and no other one knows them. The page says: "homelab is offline. 2 variables are only there, and nobody else knows their names."
- A server that is connected and doesn't say that it has what was sealed for it gets a warning on the row after 10 seconds.
- **Add:** below the value are the servers with a tick. At first, only this computer. Beside each one is why it can't be chosen: it is too old, or the project isn't there. **Another value** gives one server a value of its own. Below it: "2 servers can open this. mac-mini keeps a locked copy without the name."
- A project is the same on two servers when it has the same name there. When two projects on a server have that name, or none, the server can't be chosen for it. When two projects can't be told apart here, no other server can be chosen. A server that is off can only be chosen for all projects, and gets the variable when it is back.
- **Replace:** the same ticks, for the servers that have it. One without a tick keeps its value.
- **Servers** on a row: ticks for who has it. For a new one, a holder that is connected seals the value. Taking one away says: "hetzner-1 still knows the current value. Replace it where it came from, too."
- **Delete:** from all servers.
- **Removing a server from the group** names the variables that were on it: "It still knows their values." Afterwards, the page Environment shows **Replace these**, with **Replace** for each secret that another server has, and "Replaced" when every server that has it got a new value since. A server that only got the old value later doesn't count. What no other server has is listed by name while this app still remembers it, and after that only counted. Plain variables are not in the list. The app knows that from the age of each value, which goes along when one server gives it to another. What only another server says about that isn't believed, so a secret can stay in the list although it was replaced there. **Hide this list** ends it on this computer.

## What this protects, and what it doesn't

- **A server that wasn't chosen** never gets the name or the value in a form that it could open. The page seals, and not the server.
- **The server of the app itself** is the one that the page believes: it tells the page the keys of the others. When someone controls that one, they can give their own key, and get the next values. They can also read what is typed on that computer.
- **What others can see:** how many variables there are, which server has which ones, how long each value is, who changed them, and when.
- **Old values stay locked in the history** of every server, also after Delete. A server that had one could open it again with its key. ADE doesn't do that, but someone who controls that server can. So replace a value where it came from, and don't only delete it here.
- **Each server that has a value** can show it to whoever controls that server, for example the company that rents it out.
- **An app that may use a holder** can ask it to seal a value for another machine of the group. So it can get values to a server of its choice. That is no more than it can do with an agent there.
- **A hacked server that has a variable** can give a wrong value when it seals it for another one. So the page prefers this computer, and then servers that were given the variable, and names the one that it asks.
- **A hacked machine of the group** that may not use the others can't give them variables. It can fill the history, see [shared settings](shared-settings.md#what-this-protects-and-what-it-doesnt).
- **Agents run as the same user as the server.** What [variables.md](variables.md#the-promise) says about that is still true on each server.

## Checks

- Three servers on one computer. A secret for two of them: a search in the whole data folder of the third one, in its standard error, and in everything that it answers finds no form of the name or the value.
- A box that the page made is opened by the server, and one that a server made for another one, too.
- Refused on a server: a variable from a machine that may not use it, a label that doesn't fit, a name that isn't allowed, a plain one in the place of a secret, a key that another machine said, and an older change after the one who made the newer one lost its access.
- A server that was off gets what was chosen for it. A deleted one goes away everywhere.
- A hacked member: a far time and a split history, `null` for what it had, ids that it never got, the name of another server, an id with another name, other boxes than asked for, a wrong label, a made-up machine that speaks for it, a second removal with another time, and a pass that should reach a third server.
- In the app, suite `server-variables`: add for two of three, another value, replace on one, add a server, take one away, remove a server, **Replace these**.
