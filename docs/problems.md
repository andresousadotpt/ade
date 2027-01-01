# Problems of a server: contract

A server says when something is wrong with it, and every app that is connected to it shows a small sign. Today there is one kind: **a disk that is almost full**. Agents fail when that happens, and nobody looks at the disk. Mockup [43](design/mockups/ade-43-disk-space.png).

## Status

Built on 1 January 2027, and tested on Linux with made-up sizes of the disks: in two real servers with one app, and with pretend servers in the phone app. **Not tested yet:** a disk that is really full, a disk of the network, a real phone, and macOS.

Different from the mockup:

- The card of the phone has a small cross in the corner. Otherwise only a back button or a choice would close it, and an iPhone has no back button.
- Each copy in the list says what would be lost, as before in Settings.

## Which disks

A server looks at two places: its data folder, and the folder for the separate copies. They can be on different disks. When they are on the same disk, it is one problem and not two. Two parts of one disk that share its space, such as on Btrfs or on a Mac, count as the same disk when their size and their free space are the same. Parts of a ZFS pool have different sizes, so there it can be two problems. A folder that is not there yet counts for the disk on which it would be.

It asks the system for the free space every 20 seconds. That reads no files. **The size of the copies is counted only when somebody opens the card.**

## Two levels

| Level | When |
| --- | --- |
| `warning` | Less than 5 GB are free |
| `urgent` | Less than 1 GB is free |

- A problem ends above 6 GB, and not already at 5 GB. It stays `urgent` until more than 1.2 GB are free. So nothing comes and goes.
- Until then it keeps its `since`, also when the level changes, and also when the server starts again. For that, the server writes the file `problems.json` in its data folder when a problem begins, ends or changes its level. On a disk that is already full it can't write it, and tries again at each look. If it stays so, a warning that was dismissed can come back after a restart.
- 1 GB is 1,000,000,000 bytes, and free is what a program without special rights can use.
- A disk that gives no answer, or says that it has no size, is no problem. A disk that needs longer, such as one on the network, is asked again only when it has answered.

## For the app

```ts
type Problem = {
  id: "disk:data" | "disk:copies"   // one disk with both is "disk:data"
  kind: "disk"
  level: "warning" | "urgent"
  since: number                     // when it began, on the clock of the server
  free: number                      // bytes
  total: number
  holds: ("data" | "copies")[]      // what is on this disk
}
```

| On the WebSocket | |
| --- | --- |
| `ready` | Has `problems: Problem[]`. An older server sends none, and then the app shows none |
| `{type: "problems", problems}` | All of them again, when one begins, ends or changes its level, or when the free space changed by 100 MB or more |

| Request | Answer |
| --- | --- |
| `GET /copies/space` | `{count: number, bytes: number \| null}`: the separate copies and the space that they use. `null` when counting took longer than 10 seconds. One at a time. The same answer for 10 seconds, or until ADE deletes a copy |

An app leaves out a problem that it can't read, such as one of another kind or with another level, and keeps the connection. So a newer server can add more.

Both are also for phones, and through the way of a phone to another server. They hold only numbers and the words above.

## In the app

- **The sign** is at the bottom of the bar on the left. It is there only while a connected server has a problem that the user did not dismiss. It is yellow, and red with a mark for the stronger level.
- **The card** has one part for each problem, the worst first: "hetzner-1 is almost out of disk space. 3.2 GB left. Agents fail once it is full."
- When the separate copies are on that disk, the card says how much space they use, and a button opens their list on the page of that server. When they are on another disk, it says what is there, because deleting copies would not help.
- **The page of every server** in Servers has its separate copies, which is the same list as in Settings. It is loaded when somebody asks for it. A copy is deleted with the same question and the same rules as before, see [separate copies](sessions.md#a-separate-copy). **ADE deletes nothing by itself.**
- **The phone app** has the same sign at the top of the list of sessions, and the same card. It has no list of the copies, because a phone can't delete one. The card says where that is possible.

### Dismiss

| Choice | It comes back |
| --- | --- |
| Until it clears | When there was enough space in between |
| For 1 hour | After an hour, or when there was enough space in between |
| Until tomorrow | At midnight on the clock of this device, or when there was enough space in between |

- It counts for one problem of one server, and for its level. **When it gets worse, the stronger warning shows.** When it gets better again, a dismissed stronger warning doesn't come back as a weaker one.
- Each app keeps this for itself. What was dismissed on the phone still shows on the computer. When a server leaves the app, this goes with it.

### When a server is away

A server that is away for less than a minute keeps its warning, the one of this computer too. After that, and when it has an older version, it shows none, because nobody knows.

A computer that only controls others is not in the list of servers, so its disk is not shown.

## Checks

- Rust, with made-up sizes: both levels, nothing between 5 and 6 GB without a problem before, the end above 6 GB, `since` after a restart, one disk and two disks, a disk without an answer.
- Client: the problems of each server apart, a server with an older version, a message that is not like this contract, and one that the app can't read.
- Unit tests in the app with a made-up clock: the three ways to dismiss, a dismissed warning that gets worse and then better, one that ended and began again, and two servers.
- App suite `problems`, with two servers: the card names the right one, and its button opens the copies of that server. One stops, and a new page says nothing about its disk. The size of the copies is not asked before the card is open.
- Phone suite `phone-more`: the sign and the card about another server, who counts the copies, and a dismissed warning that gets worse. The server tests connect a phone to two real servers.
