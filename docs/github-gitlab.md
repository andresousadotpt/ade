# GitHub and GitLab: contract

Step 6 of the [build order](README.md#build-order), its first part. The reasons are in [report 09](research/09-github-gitlab.md). The pictures are mockup 15. They are two [apps](apps.md) of the marketplace. It builds on [variables.md](variables.md): what that page says about secrets counts here too.

This part connects accounts, and reads projects, issues, requests, checks and comments. The screens that show them, and everything that writes, are in [issues.md](issues.md).

## Status

Built on 1 January 2027. Tested against pretend servers of both APIs, and with pretend `gh` and `glab` programs. Not tested: a real account, a real GitLab, the real `gh` and `glab`, and a Mac.

A second agent did a [security review](#security-review) on the same day.

## Words

- **Code host:** GitHub or a GitLab. Only on this page and in the code. The app always says which one. A GitLab can be gitlab.com or someone's own.
- **Account:** one sign-in at one code host.
- **Change:** a pull request or a merge request. In the code only. The app says **PR #12** and **MR !12**.

## Included

1. **Connect** with an access token, which is checked before it is saved.
2. Or through the programs `gh` and `glab`, when the user is signed in there.
3. GitLab at any address with `https`, also with a certificate of its own.
4. What a token may do, and a warning when that is a lot.
5. Several accounts for each, with names of the user. Each can be renewed and disconnected.
6. One layer in the server that looks the same for both.

**Left out:** signing in with the browser (it needs a registered app), GitHub Enterprise (nobody could try it), deploy tokens, and anything that writes. Writing is in [issues.md](issues.md#writing-at-github-and-gitlab).

## Where it lives

**The accounts belong to the computer with the app, and stay there.** They are not in the shared settings, and no other server gets them. So a server that is hacked has no token. The requests below are only on the desktop's port: not for phones, not for other computers, and not for agents. A computer that only controls others has them too.

A backup has no accounts. After a restore, the user connects again.

## The token

- It is sealed in the same store as secrets, with the key of this computer, and together with the kind of host, the address, the login and the certificate. So an entry that someone moved is noticed.
- In the server it is the same kind of secret: it can't be printed, and it is wiped from memory when it is not needed. The copy inside of a request is not wiped. It is in no log, error, event or answer. An answer of a code host that has the token in it is refused.
- **It never goes to an agent**, to a command or to a terminal, and there is no variable for it. But programs of the same user can look into each other, as [variables.md](variables.md#the-promise) says. And an agent can run `gh` or `glab` itself, when they are signed in. The dialog says so.
- It goes only to the address of its account, in a header, over `https`. The server never follows a redirect, because that could lead it somewhere else. **With `glab`, that is up to `glab`:** it sends the requests itself, and whether it follows a redirect was not checked.
- **Nothing that a code host says in an error is shown or logged.** It could repeat the token. ADE uses its own words.
- Disconnecting deletes the token here. It still works until it ends, so the app says where to delete it.

**With `gh`**, the server runs `gh auth token --hostname github.com --user <login>` when it needs one, and keeps the answer in memory for at most 5 minutes. It never stops that command early, because [its manual](https://cli.github.com/manual/gh_auth_token) says that this can lose the login.

`gh` can have several accounts itself. So ADE asks GitHub with each new token who it is, and uses it only when that is still the login of the account. To add a second one, the user first runs `gh auth switch`.

**With `glab`**, which knows only addresses without a path, the server runs `glab api --hostname <host> --include …` for each request, and never sees the token. `glab` renews its login itself, and a second program that did that would break it. It has one person for each address, so ADE asks at least every 5 minutes who it is. In between, a switch is not noticed.

**Only one `gh` and one `glab` runs at a time**, in the whole server. Two that renew a sign-in together could lose it. One that hangs holds up the others, and is not ended.

Both get a [clean environment](variables.md#a-clean-environment-for-agents), no terminal and no input. They are found as agents are. **Neither was tried with a real sign-in.**

## What a token may do

| | Where it comes from |
| --- | --- |
| GitHub, classic token or `gh` | The header `X-OAuth-Scopes` of any answer |
| GitHub, fine-grained token, or an empty header | GitHub doesn't say. The app says so, and never guesses |
| GitHub, when it ends | The header `GitHub-Authentication-Token-Expiration` |
| GitLab | `GET /personal_access_tokens/self`: `scopes`, `granular_scopes`, `expires_at` |
| `glab` with a browser sign-in | GitLab doesn't say there. The app says so |

The server passes the names on, at most 100, and the app explains them. For GitHub, every answer has them, so the app shows the newest. For GitLab, they are from when the account was connected or renewed. **A warning** comes with the ones that can do more than these screens need: for GitHub `repo` (it can also push and merge), `workflow`, `delete_repo`, and everything with `admin`, `write:packages` or `delete:packages`. For GitLab `api` (everything that you can do there), `sudo`, `admin_mode` and `write_repository`. An unknown name is shown as it is, with the warning. For reading, GitHub needs a fine-grained token with reading rights for issues, pull requests, actions and commit statuses. GitLab needs `read_api`. **To write too**, GitHub needs the rights to write for issues and pull requests, and GitLab needs `api`. The page for a new token is filled in for reading only, and the app says what to change.

## Accounts

```ts
type CodeAccount = {
  id: string
  kind: "github" | "gitlab"
  address: string                 // "https://github.com", "https://git.acme.dev/gitlab"
  login: string; name: string
  givenName: string | null        // what the user calls it, at most 60 letters
  how: "token" | "program"        // gh or glab
  rights: string[] | null         // null: the code host doesn't say
  endsAt: number | null           // when the token ends. null: never, or nobody knows
  state: "ok" | "ended"           // ended: the code host refused it
  limitedUntil: number | null     // the code host asked to wait
  certificate: boolean            // it has a certificate of its own
  addedAt: number
}
type Wanted = { kind: "github" | "gitlab"; address: string; how: "token" | "program"; token?: string; certificate?: string; givenName?: string }
```

| Request | Answer |
| --- | --- |
| `GET /code/accounts` | `{accounts: CodeAccount[]}`. Asks no code host |
| `POST /code/program` | `{kind, address}`. Answers `{state: "missing" \| "signed_out" \| "ready", login: string \| null}` for `gh` or `glab` |
| `POST /code/check` | A `Wanted`. Answers `{account: {login, name, rights, endsAt}}`, and saves nothing |
| `POST /code/accounts` | A `Wanted`. Checks it once more, saves it, and answers `{account}`. `409` when this login is there already at this address |
| `POST /code/accounts/:id/name` | `{name}`. An empty one takes the name away. `{ok: true}` |
| `POST /code/accounts/:id/renew` | `{token}`. It must be of the same login, otherwise `400`. Answers `{account}` |
| `POST /code/accounts/:id/remove` | `{ok: true}` |

- At most 20 accounts. A token has 1 to 500 letters, numbers and signs, and no spaces. A certificate has at most 64 KiB of PEM.
- **An address** is `https`, with a host, and maybe a port and a path. No user name, no question mark and no `#`. For GitHub, it is always `https://github.com`, and the requests go to `https://api.github.com`.
- After each change, desktop apps get `{type: "code"}` and ask again. It holds no names.

## One layer for both

```ts
type CodeProject = { path: string; name: string; url: string; private: boolean; archived: boolean; branch: string | null }
type Trust = "inside" | "outside" | "unknown"   // does this person belong to the project?
type Person = { login: string; trust: Trust }
type CodeItem = {
  kind: "issue" | "change"
  project: string; number: number; url: string; title: string
  state: "open" | "closed" | "merged"; draft: boolean
  author: Person; createdAt: number; updatedAt: number; labels: string[]; comments: number | null
}
type CodeDetail = CodeItem & {
  text: string                                  // as it was written, with everything that a page would hide
  change: {
    from: string; to: string; commit: string    // the branches, and the last commit
    fork: boolean                               // the branch is in another project
    added: number | null; removed: number | null; files: number | null
    merge: "ready" | "checking" | "conflicts" | "blocked" | "no"   // no: it is a draft, closed or merged
    reason: string | null                       // GitLab's own reason, as its name in the API
    approvals: { by: string[]; wanted: number | null; changes: string[] }
  } | null
}
type CodeComment = { id: string; author: Person; text: string; at: number; path: string | null; line: number | null; resolved: boolean | null; thread: string; code: CodeLine[] }
type CodeLine = { kind: "same" | "added" | "removed"; old: number | null; new: number | null; text: string }
type CodeCheck = { id: string; name: string; state: "waiting" | "running" | "passed" | "failed" | "warning" | "skipped"; url: string | null; group: string | null; took: number | null; says: string | null; file: string | null }
// Every url is made from the address of the account, except that of a check, which can be anywhere. That one is https.
```

| Request | Answer |
| --- | --- |
| `GET /code/accounts/:id/projects?page=` | `{projects: CodeProject[]; next: string \| null}`: those where the user is a member, the last used first |
| `GET /code/accounts/:id/items?list=review\|created\|assigned&page=` | `{items: CodeItem[]; next}`. `review` and `created` are changes, `assigned` are issues. Only open ones. GitLab keeps a change in `review` after the user looked at it, GitHub doesn't |
| `GET /code/accounts/:id/items?project=&kind=&page=` | `{items; next}`: the open issues or changes of one project |
| `GET /code/accounts/:id/item?project=&kind=&number=` | `{item: CodeDetail}` |
| `GET /code/accounts/:id/comments?project=&kind=&number=&page=` | `{comments: CodeComment[]; next}`, the oldest first. On GitHub, the comments on lines and the texts of reviews come after the others |
| `GET /code/accounts/:id/checks?project=&number=&commit=` | Only GitHub needs the commit. `{checks: CodeCheck[]; partly: boolean}`. `partly`: the token can't see all of them, or there are more |

- **`code`** has the lines that a comment of a review is about: the line itself and three before it, or up to 12 when the comment is about several. They are as they were when it was written. GitHub sends them along. For GitLab, ADE asks for the versions of the request, and for at most 3 of them per page. Without an answer, `code` is empty.
- **`took`** is in milliseconds. **`says`** and **`file`** say what failed, without the log. On GitHub that is the title of the check or its first note to a line, for the first 3 checks that failed. On GitLab it is "1 of 212 failed" from the report of the tests, or GitLab's own reason.

- **A page has up to 50**, and can have fewer also when more follow. `next` is the `page` to ask for. That there is more comes from the code host's own header, but never its address.
- **Trust:** for GitHub, `OWNER`, `MEMBER` and `COLLABORATOR` are inside. For GitLab, members with the role Developer or more. What nobody says is `unknown`, and counts as outside. On GitHub, someone inside may have only the right to read. So nothing that changes something may depend on this alone.
- **GitLab says "approved" when nobody approved**, so only names and numbers are passed on.
- A job that may fail is a `warning`. `group` is the stage of GitLab's pipeline, or the app that made the check.
- **All texts are plain and come from strangers.** They are cut at 256 KiB. The page makes hidden characters visible, and shows no image and no link that it didn't check.

## When something is wrong

Every error has `{error, code, until?}`, with words of ADE and one of these codes:

| `code` | When |
| --- | --- |
| `ended` | The code host refused the token. The account says so until it is renewed |
| `no_rights` | The token may not do this. For GitHub also: the organisation has not allowed it |
| `not_found` | It is not there, or the token may not see it. Nobody can tell which |
| `limited` | Too many requests. `until` says when to try again. Until then, the server asks nothing |
| `unreachable` | No answer in 30 seconds, or no connection |
| `certificate` | The connection is not safe. For a GitLab of one's own, a certificate can be added |
| `strange` | An answer that ADE doesn't understand, also a redirect |
| `program` | `gh` or `glab` is not installed any more |

- **A certificate of one's own** makes two things good: exactly this certificate, whatever name is in it, and those that it signed, with the right name. Both only until they end. ADE keeps only the certificates of the text, and not a key that stands next to them. All others are checked as usual, and the token is sent only after that.
- ADE asks a code host directly. It knows no proxy, and not the certificates that someone added to the system.
- At most 4 requests at a time for each account. More wait.
- An answer has at most 8 MiB, 20,000 objects and 400,000 values. Lists are cut at the number that was asked for.
- The limits come from the headers: `Retry-After`, `X-RateLimit-*` and `RateLimit-*`.

## In the app

**Marketplace, Apps, GitHub** and **GitLab**: the accounts as in mockup 15, with **Connected**, **Ends in 5 days**, **Ended** or **Waits until 14:32**, and **Renew** and **Details**. **Add account** asks how: the program first when it is signed in, otherwise the token. For a GitLab, it also asks for the address, and looks for `glab` only when the field is left. The token field is a password field. **Create a token** opens the page of the code host, with the rights filled in where it can do that.

Looking for `gh` or `glab` uses their sign-in to ask who it is. That happens after the click on **Connect** or **Add account**, and never before.

After the check, and before **Connect**, the dialog shows who it is, when the token ends, and what it may do. The user can give the account a name there, or later in its details.

## Checks

1. Against pretend servers of both APIs: each request above, several pages, slow answers, limits with each header, a token that ended, missing rights, a redirect, an answer that is too large or no JSON, and a wrong certificate.
2. With pretend `gh` and `glab` programs: missing, signed out, slow, a login that was renewed, and one of another person.
3. No token in the database in the clear, in a log, an error, an event, an answer, the environment of an agent or a command, and not after the code host repeats it in an error.
4. Not from a phone, another computer, a page of another origin, or an agent.
5. Two accounts never mix: no token goes to the address of the other one.

For the tests, `--code-test <origin>` stands for `https://api.github.com` and lets a GitLab have an address with `http` on this computer. It must be on `localhost`. An answer then gets only 3 seconds.

## Security review

On 1 January 2027, a second agent that didn't write the code looked for ways around this page. It found none for a phone, another computer, another web page or an agent, and no token in a log, an error or the environment of an agent. It found 4 medium and 9 low problems. All are fixed, and [its tests](../crates/ade-daemon/tests/server/codehosts/attacks.rs) are kept:

- Four small answers of a hostile GitLab needed 3145 MiB of memory. Now the same test needs at most 103 MiB, both in a debug build.
- Several `gh` or `glab` could run together, and an account could become another person after `gh auth switch`.
- The certificate was not part of what is sealed. A key that was pasted with it was saved in the clear.
- Lists and rights had no limit, waiting questions went out after a limit, and a `glab` that left something behind kept its place.
- A token that came back as a name was saved. New rights, an empty list of rights, and a certificate that had ended were not noticed.

**The fixes were not reviewed again.** Not looked at: real accounts, the real `gh` and `glab`, and a Mac.
