# GitHub and GitLab: issues, pull requests and merge requests in one place

Research date: 31 December 2026. Facts carry a source link. **[Inference]** marks my own reasoning. No account, login or token was used. [Section 9](#9-what-i-could-not-verify) lists the gaps.

This builds on [02-connections.md](02-connections.md) (gateway, keychain, sign-in kinds) and [04-remote-servers.md](04-remote-servers.md) (one daemon per machine). It does not repeat them.

## Summary

**One area works for both hosts.** Lists, issue detail, comments, labels, drafts and "Start session" fit one model. Three parts of the detail pane must differ by host: approvals, checks, and the reason a merge is blocked.

| Question | Decision |
| - | - |
| Sign-in, GitHub | Reuse the `gh` login. Next: sign in with a code, using your own GitHub App. Last: paste a token |
| Sign-in, GitLab (any instance) | Reuse the `glab` login. Next: paste a fine-grained token. Last: browser sign-in with your own OAuth application |
| Self-managed GitLab | Supported from the start. Ask for the address, then test it. Allow a custom certificate file |
| GitHub Enterprise Server | Cheap to allow: a different base address. Mark it "not tested" until someone tries it |
| Where the token lives | On the Mac, for the app's own screens. Never sent to a server or to an agent |
| Git push on a server | That server's own Git credential. The app's token is not used |
| Keeping it fresh | Poll: every minute while the area is visible, every 5 minutes otherwise. No public server needed |
| Rate limits | About 15% of the hourly limit on GitHub and 8% on GitLab for 10 projects |
| Merge and approve | Your buttons in the app. Agents: Block by default |
| Text from strangers | Show a "What the agent will read" step before the session starts |

**Wording for the mixed list.** Name lists by your relationship to the item, not by the host's noun:

- **Needs your review**, **Created by you**, **Assigned to you**, **All issues**.
- Each row shows the host's own short name and sign: `PR #12` or `MR !12`.
- If only one host is connected, use its noun: "Your pull requests" or "Your merge requests".

**Six findings that change the design**

1. **A GitLab MCP connection cannot fill these screens.** Its sign-in gives a token with only the `mcp` scope, and that token [cannot call the REST API directly](https://docs.gitlab.com/user/model_context_protocol/mcp_server/). The app needs its own GitLab sign-in, separate from the agent's.
2. **GitLab can say "approved" when nobody approved.** With no approval rules, [`approved` is `true` even when `approved_by` is empty](https://docs.gitlab.com/api/merge_request_approvals/). Show names or a count, never the flag alone.
3. **A GitHub push token can also merge.** The merge endpoint needs [Contents: write](https://docs.github.com/en/rest/authentication/permissions-required-for-fine-grained-personal-access-tokens), the same permission as a push. Blocking "merge" in the gateway does not stop an agent that holds the server's push token. Only branch protection does.
4. **GitHub's notifications API is not a safe base.** Its docs say it [supports only classic personal access tokens](https://docs.github.com/en/rest/activity/notifications). Use search queries instead.
5. **"Create pull request" is two steps on two machines.** The server pushes the branch. The Mac opens the pull request. The button must show both, and what happens when one fails.
6. **GitHub now has live events without a public server**, called [Event Streams](https://docs.github.com/en/integrations/how-tos/using-github-event-streams). It is in preview behind a wait list, so treat it as a later speed-up.

## 1. Sign-in

### GitHub.com

| Order | Method | Good for | Limits |
| - | - | - | - |
| 1 | **Use the `gh` login** | No setup. Works on every repository you can reach | Broad: `gh` asks for at least [`repo`, `read:org` and `gist`](https://cli.github.com/manual/gh_auth_login) |
| 2 | **Sign in with a code** (device flow), your own GitHub App | Narrow permissions, chosen repositories | Reaches only [repositories where the app is installed](https://docs.github.com/en/apps/creating-github-apps/authenticating-with-a-github-app/generating-a-user-access-token-for-a-github-app) |
| 3 | **Paste a fine-grained token** | One account or organization | See below |

How to do each one:

- **`gh`:** run [`gh auth token --hostname <host>`](https://cli.github.com/manual/gh_auth_token) each time, and keep the result in memory only. `gh` now uses expiring logins by default and replaces them on refresh. Its manual warns not to stop the command midway, because [that can lose the login](https://cli.github.com/manual/gh_auth_token). Do not store your own copy.
- **Device flow:** needs [no client secret](https://docs.github.com/en/apps/oauth-apps/building-oauth-apps/authorizing-oauth-apps). The code lasts 15 minutes. GitHub's browser flow still requires a secret, even with PKCE, so it suits a desktop app less well.
- **Fine-grained token:** GitHub accepts a [link that fills in the name, permissions and expiry](https://docs.github.com/en/authentication/keeping-your-account-and-data-secure/managing-your-personal-access-tokens). Use it, so the user only clicks "Generate".

**Fine-grained token gaps.** They [cannot](https://docs.github.com/en/authentication/keeping-your-account-and-data-secure/managing-your-personal-access-tokens) contribute to public repositories where you are not a member, work where you are an outside collaborator, cover several organizations at once, or call the Checks API. **[Inference]** With such a token, read check results from the Actions and commit status endpoints, and tell the user when other checks may be missing.

**OAuth apps and organizations.** New organizations [restrict OAuth apps by default](https://docs.github.com/en/organizations/managing-oauth-access-to-your-organizations-data/about-oauth-app-access-restrictions). The user may see personal repositories but nothing from work. Show "Waiting for your organization to approve", not an empty list.

**Expiry.** App sign-ins last [8 hours, with a 6-month refresh token](https://docs.github.com/en/apps/creating-github-apps/authenticating-with-a-github-app/refreshing-user-access-tokens). Each refresh token works once. From 5 January 2027, new apps on GitHub.com get only expiring tokens.

### GitHub Enterprise

- Enterprise Server uses `https://HOST/api/v3` for REST and `https://HOST/api/graphql` for GraphQL. GHE.com uses `https://api.SUBDOMAIN.ghe.com`. T3 Code handles all three in [one short function](https://github.com/pingdotgg/t3code/blob/67949218eaacc114109c912010a1f775cc15f9b1/packages/source-control-github/src/server/GitHubRequestPolicy.ts).
- `gh` signs in to it with `--hostname`. It is the cheapest route, because your own GitHub App would have to be registered again on each server.
- Rate limits are [off by default](https://docs.github.com/en/enterprise-server@3.23/rest/using-the-rest-api/rate-limits-for-the-rest-api).
- Expiring logins need [version 3.23 or later](https://cli.github.com/manual/gh_auth_login). Older servers may lack newer GraphQL fields.

### GitLab: gitlab.com and self-managed

| Order | Method | Good for | Limits |
| - | - | - | - |
| 1 | **Use the `glab` login** | No setup. Handles custom certificates and instance addresses | OAuth scopes are [`openid`, `profile`, `read_user`, `write_repository`, `api`](https://docs.gitlab.com/cli/authentication/) |
| 2 | **Paste a fine-grained token** | Exact permissions | [Generally available from GitLab 19.2](https://docs.gitlab.com/auth/tokens/fine_grained_access_tokens/). Lasts at most 365 days by default |
| 3 | **Browser sign-in, your own OAuth application** | Automatic renewal without `glab` | The user registers an application on each instance |

How to do each one:

- **`glab`:** call `glab api --hostname <host> ...` and let `glab` refresh. Its OAuth logins last [2 hours, and a refresh cancels both old tokens](https://docs.gitlab.com/api/oauth2/). A second program that refreshes the same login would break it.
- **Self-managed with `glab`:** GitLab ships a [ready-made application for `glab`](https://docs.gitlab.com/integration/oauth_provider/) on newer instances. GitLab's page says from 19.6. The [`glab` page](https://docs.gitlab.com/cli/authentication/) says from 19.7. On older instances, someone must create one.
- **Own application:** use PKCE, which needs [no secret](https://docs.gitlab.com/api/oauth2/). Untick **Confidential**. Request `api`. Register one fixed loopback address, as `glab` does with `http://localhost:7171/auth/redirect`.
- **Device flow** also exists, [from GitLab 17.9](https://docs.gitlab.com/api/oauth2/). It helps when the sign-in starts on a server.
- **Do not reuse `glab`'s or `gh`'s client ID** for your own sign-in window. The consent screen would then name another product. **[Inference]**

**Project access tokens are the wrong tool for the lists.** Each one acts as a [bot user](https://docs.gitlab.com/user/project/settings/project_access_tokens/), so "needs your review" would be empty. On gitlab.com they also need Premium or Ultimate. They suit a server's push credential.

**The user may be forced to use fine-grained tokens.** A group or a self-managed instance can [require them after a set date](https://docs.gitlab.com/auth/tokens/fine_grained_access_tokens/). Older tokens then stop working for that group.

**Missing permission can look like missing data.** With a fine-grained token, a GraphQL read returns [`null` or an empty list, without an error](https://docs.gitlab.com/auth/tokens/fine_grained_access_tokens/). Test each permission once at setup, and show "Pipelines: no access", not "No pipelines".

### What the self-managed form needs

1. **Address**, including a port or a path such as `https://example.com/gitlab`. Suggest addresses found in the user's Git remotes, as `glab` does.
2. **Certificate**, shown only after a certificate error: "Choose a certificate file". `glab` supports a [custom CA file and client certificates](https://docs.gitlab.com/cli/connection/). It can also skip checks. **[Inference]** Do not offer that. The token would travel over an unchecked connection.
3. **SSH host**, only if it differs.
4. **Test result:** version, account name, and which features this version lacks.

### Smallest permissions

| Task | GitHub App or fine-grained token | GitLab fine-grained token | GitLab classic or OAuth scope |
| - | - | - | - |
| Read issues | Issues: read | Work Item: Read | `read_api` |
| Read pull or merge requests | Pull requests: read | Merge Request: Read | `read_api` |
| Read checks and logs | Actions: read, Commit statuses: read, Checks: read (app only) | Pipeline: Read, Job: Read | `read_api` |
| Read review to-dos | Not needed, use search | Todo: Read | `read_api` |
| Comment | Issues or Pull requests: write | Work Item: Create, or the merge request equivalent | `api` |
| Create | Pull requests: write | Merge Request: Create | `api` |
| Run a check again | Actions: write | Job: Run, Pipeline: Update | `api` |
| Approve | Pull requests: write | Merge Request: Approve | `api` |
| Merge | **Contents: write** | Merge Request: Merge | `api` |
| Push code | Contents: write, plus Workflows: write for workflow files | Code: Push | `write_repository` |

Sources: [GitHub permissions](https://docs.github.com/en/rest/authentication/permissions-required-for-fine-grained-personal-access-tokens), [GitLab REST permissions](https://docs.gitlab.com/auth/tokens/fine_grained_access_tokens_rest/), [GitLab Git permissions](https://docs.gitlab.com/auth/tokens/fine_grained_access_tokens_other/), [GitLab scopes](https://docs.gitlab.com/integration/oauth_provider/).

GitLab separates push from merge. GitHub does not.

**[Inference]** Offer two levels at sign-in: **Read only** and **Read, comment and create**. Ask for merge separately, the first time the user presses Merge. With a reused CLI login the token is already broad, so say so: "This login can also merge and push."

## 2. Where each list and detail comes from

**Use GraphQL for lists and the detail pane. Use REST for writes, logs and "All issues".** Both hosts can fill the three personal lists with one GraphQL call.

### Lists

| List | GitHub | GitLab |
| - | - | - |
| Needs your review | Search: `is:pr is:open review-requested:@me` | GraphQL `currentUser.reviewRequestedMergeRequests`. REST: `GET /merge_requests?scope=reviews_for_me` |
| Created by you | Search: `is:pr is:open author:@me` | GraphQL `authoredMergeRequests`. REST: `scope=created_by_me` |
| Assigned to you | Search: `is:issue is:open assignee:@me` | GraphQL `currentUser.workItems`. REST: `GET /issues?scope=assigned_to_me` |
| All issues | `GET /repos/{owner}/{repo}/issues`, one per project | `GET /projects/:id/issues`, one per project |

Sources: [GitHub search terms](https://docs.github.com/en/search-github/searching-on-github/searching-issues-and-pull-requests), [GitLab merge requests](https://docs.gitlab.com/api/merge_requests/), [GitLab issues](https://docs.gitlab.com/api/issues/), and both hosts' public GraphQL schemas.

Traps:

- **"Needs your review" means different things.** GitHub drops an item [once you review it](https://docs.github.com/en/search-github/searching-on-github/searching-issues-and-pull-requests). GitLab keeps it. Filter GitLab by review state, or finished reviews will stay in the list. T3 Code [does this](https://github.com/pingdotgg/t3code/blob/67949218eaacc114109c912010a1f775cc15f9b1/packages/source-control-gitlab/src/server/GitLabPullRequestProvider.ts).
- **Team requests:** `review-requested` includes your teams. `user-review-requested:@me` means only you. Offer "Only direct requests".
- **GitHub's issue list also returns pull requests.** Drop items with a `pull_request` field.
- **gitlab.com refuses** a list of [every issue on the instance](https://docs.gitlab.com/api/issues/), so "All issues" must go project by project. That is what the screen needs anyway.

**Measured cost on GitLab.** I sent these queries signed out and read the score GitLab returned. The two merge request lists, with pipeline, approval, label and reviewer fields, scored 120. The issue list scored 17. The limit for signed-in users is [250](https://docs.gitlab.com/api/graphql/). So all three fit in one call.

### Detail pane

| Part | GitHub | GitLab |
| - | - | - |
| Description, labels, milestone, draft | GraphQL `PullRequest` | GraphQL `MergeRequest` |
| Review threads | `reviewThreads`: `isResolved`, `isOutdated`, `path`, `line` | `discussions`: `resolvable`, `resolved`, then `notes` |
| Review result | `reviewDecision`: approved, changes requested, review required | `approvedBy`, `approvalsRequired`, `approvalsLeft`, and each reviewer's state |
| Checks | `statusCheckRollup`: one state plus a flat list | `headPipeline`: stages, then jobs. Child pipelines are separate |
| Why it cannot merge | `mergeable` and `mergeStateStatus`. Often just `BLOCKED` | `detailedMergeStatus`: [more than 20 exact reasons](https://docs.gitlab.com/api/merge_requests/#merge-status) |
| Failure log | `GET /repos/{owner}/{repo}/actions/jobs/{job_id}/logs`. Only for GitHub Actions | `GET /projects/:id/jobs/:job_id/trace` |
| Linked issues | `closingIssuesReferences` | The work item's "Development" part lists closing merge requests |

- **One call** covers the pane on both hosts. Load the diff, logs and older comments only when opened.
- **Merge status is worked out late.** Both hosts may answer "unknown" or "checking" first. Ask again after a few seconds, and show "Checking if this can merge".
- **Merge safely.** Send the commit the user was looking at (`sha` on both hosts). The host then refuses if someone pushed since.
- **Not every GitHub check has a log.** Checks from other services only have a link. Show "Open in <service>", and disable "Fix failing check" unless there is something for the agent to read.

### GitLab issues are becoming "work items"

GitLab now puts issues, tasks, epics and incidents in [one Work items list](https://docs.gitlab.com/user/work_items/), and `/issues/12` redirects to `/work_items/12`. The work items REST API is [in beta](https://docs.gitlab.com/api/issues/).

**[Inference]** Read through GraphQL `workItems` where available, with the REST issues API as the fallback for older instances. Accept both kinds of link. Show issues, tasks and incidents in v1. Leave epics out, because they belong to groups, not projects.

## 3. Keeping it fresh

### What each host allows

| | GitHub.com | gitlab.com |
| - | - | - |
| Hourly limit, signed in | [5,000 REST requests](https://docs.github.com/en/rest/using-the-rest-api/rate-limits-for-the-rest-api), plus [5,000 GraphQL points](https://docs.github.com/en/graphql/overview/rate-limits-and-query-limits-for-the-graphql-api) | [5,000 requests on Free](https://docs.gitlab.com/user/gitlab_com/rate_limits/). Higher on paid plans |
| Short-term limit | 900 REST points a minute. [30 REST searches a minute](https://docs.github.com/en/rest/search/search) | [100 API requests a minute on Free](https://docs.gitlab.com/user/gitlab_com/rate_limits/) |
| Shared with | Every app and token you use | Every app and token, plus your browser and Git over HTTPS |
| Unchanged answers (`304`) | [Free](https://docs.github.com/en/rest/using-the-rest-api/best-practices-for-using-the-rest-api) for REST | Supported, but **not free** (see below) |
| Change feed | Notifications: classic tokens only | [To-Do list API](https://docs.gitlab.com/api/todos/) |
| Push without a public server | Event Streams, preview | None documented that I found |

**The GitLab `304` test.** I sent one public request twice, the second time with its `ETag`. GitLab answered `304`, but its count of my requests still rose by one. A `304` therefore saves data, not quota.

**Self-managed limits** are [off by default](https://docs.gitlab.com/administration/settings/user_and_ip_rate_limits/) for signed-in API requests, and the administrator decides. Read the response headers, not a fixed number.

### GitHub Event Streams

You subscribe to one pull request and keep a connection open. GitHub sends a small event when the head, state, a review, a conflict or a check suite changes. [Limits](https://docs.github.com/en/integrations/how-tos/using-github-event-streams): GitHub.com only, wait list, 100 subscriptions, 24 hours each, nothing for issues or ordinary comments, and no replay of missed events. T3 Code already uses it and falls back to polling.

**[Inference]** If you get access, use it only for pull requests linked to an active session.

### Suggested schedule

| What | When | Method |
| - | - | - |
| Three personal lists | Every 60 s while visible. Every 5 min in the background | 1 GraphQL call per host |
| All issues | On open, then every 5 min while visible | 1 REST call per project |
| Open detail pane | Every 15 s while checks run, else every 60 s | 1 GraphQL call |
| Items linked to active sessions | Every 2 min | 1 grouped GraphQL call |
| After the user or an agent acts, or the Mac wakes | At once | The affected item only |

### Budget for 10 projects

Assumes 6 on GitHub.com, 4 on gitlab.com Free, one pane open all hour with checks running, and 10 linked items. **[Inference]** GitHub points use its published formula. I did not measure them.

| Per hour | GitHub | GitLab |
| - | - | - |
| Personal lists | 60 calls × 3 points = 180 | 60 |
| All issues | Up to 72 REST | 48 |
| Open pane | 240 calls × 2 points = 480 | 240 |
| Linked items | 30 calls × 2 points = 60 | 30 |
| **Total** | **720 of 5,000 points, 72 of 5,000 REST** | **378 of 5,000** |

There is room to spare. The likely problems are elsewhere:

- **Agents spend the same allowance.** Ten agents that run `gh pr checks --watch` can use it up. T3 Code [keeps the last 10% for the user's own clicks](https://github.com/pingdotgg/t3code/blob/67949218eaacc114109c912010a1f775cc15f9b1/packages/source-control-github/src/server/GitHubQuota.ts). Copy this, with a 20% reserve.
- **GitLab's 100 a minute** can be reached when the app opens many projects at once. Queue requests.
- **Every daemon must not poll.** Only the Mac polls, once per account.

When limited, keep the old data on screen: "Updated 6 min ago. GitHub asked us to wait until 14:32."

## 4. Terms and mapping

| Concept | GitHub | GitLab | One model? | In the app |
| - | - | - | - | - |
| Proposed change | Pull request, `#12` | Merge request, `!12` | Yes | `PR #12`, `MR !12` |
| Issue | Issue, `#12` | Issue, `#12`. Now a type of work item | Yes | `Issue #12` |
| Numbers | Shared: `#12` is an issue **or** a pull request | Separate: `#12` and `!12` can both exist | No | Always show the type and the project |
| Container | `owner/repo` | `group/subgroup/project`, any depth | Yes | Shorten the middle, never the end |
| Automated checks | Checks and commit statuses, flat | One pipeline with stages and jobs | List: yes. Detail: no | See below |
| Approval | A review: approve, request changes, comment | Approve and unapprove. Rules need Premium | Partly | See below |
| Request changes | Blocks if the repository requires reviews | Blocks [only on Premium and Ultimate](https://docs.gitlab.com/user/project/merge_requests/reviews/) | Partly | Same button. Different note |
| Line comments | Review threads | Threads (API: "discussions") | Yes | "Threads", "2 unresolved" |
| General comments | One flat list | Can also be threads, and some can be resolved | Mostly | Allow replies on GitLab |
| Labels | Plain | Plain, or [scoped](https://docs.gitlab.com/user/project/labels/#scoped-labels): `key::value`, one value per key, Premium | Yes | Draw scoped labels in two parts. Choosing one replaces the other |
| Issue status | [Statuses, in preview](https://docs.github.com/en/issues/tracking-your-work-with-issues/learning-about-issues/about-issue-statuses) | [Statuses, Premium](https://docs.gitlab.com/user/work_items/status/) | Open or closed only | Show the status if present. Do not require it |
| Milestone | Per repository | Per project or group | Yes | "Milestone" |
| Draft | A flag | A flag, also set by `Draft:` in the title | Yes | "Draft" |
| Merge later | Auto-merge, merge queue | Auto-merge, merge train | Yes | "Merge when ready" |
| Merge methods | Merge, squash, rebase | Set by the project, plus a squash option | Partly | Offer only what the host reports |
| Assignee and reviewer | Both | Both. Several assignees need a paid plan | Yes | Same |
| Close an issue on merge | `Closes #10` | `Closes #10` | Yes | Tick box in the create form |

### Where the interface must differ

1. **Approvals.** GitHub: "Approved", "Changes requested" or "Review required", with faces. GitLab: "1 of 2 approvals" when rules exist, otherwise "No approval required" with names if any.
2. **Checks.** GitHub: a flat list, required ones first. GitLab: stages in order with their jobs. Mark jobs that are allowed to fail as warnings, not failures.
3. **Why it cannot merge.** GitLab gives the exact reason, so print it. GitHub often gives only "blocked". Then write "Blocked by this repository's rules" and list what you can work out, such as failing required checks or a missing review.
4. **Verbs.** "Run failed checks again" for GitHub. "Retry failed jobs" for GitLab.

### Wording for the mixed list

| Place | Text |
| - | - |
| Area | **Issues and reviews** |
| Lists | **Needs your review**, **Created by you**, **Assigned to you**, **All issues** |
| Type filter | **Issues**, **PRs and MRs** |
| Row reference | Host icon, then `PR #12` or `MR !12`, then the project |
| Row state, one word or phrase | **Draft**, **Checks running**, **Checks failing**, **Needs approval**, **Changes requested**, **Conflicts**, **Ready to merge** |
| Sentence covering both | "pull requests and merge requests" |
| Detail title and buttons | The host's own words: "Merge pull request", "Approve merge request" |
| Fix button | **Fix failing check** on GitHub, **Fix failing job** on GitLab |
| Session row | `PR #12 · Checks failing` or `MR !12 · Checks failing` |
| Screen reader | "Merge request 12 in group/project, checks failing" |

"Checks" is safe as the shared word in lists, because GitLab users read it as "pipeline checks". **[Inference]** The GitLab detail tab should still say **Pipeline**.

Avoid invented nouns such as "change request". T3 Code uses it in its code, but [shows "PR" and "MR" to users](https://github.com/pingdotgg/t3code/blob/67949218eaacc114109c912010a1f775cc15f9b1/packages/source-control-gitlab/src/shared/definition.ts).

Link a session to an item by its **full web address**, not its number. Numbers repeat across projects and types.

## 5. Who does what

### The split

**[Inference]** The app does what the user clicks. The agent does the work, and asks before it writes to the host.

| Action | Done by | Default for the agent |
| - | - | - |
| Show lists and detail, refresh | App | None |
| Read the linked item, its threads and failure logs | App puts them in the prompt. Agent can read again through the gateway | Allow, this project only |
| Read other items in the same project | Agent, gateway | Allow |
| Read other projects | Agent, gateway | Block |
| Commit | Agent, local Git | Session's own rules |
| Push the session's branch | Daemon, or the agent through Git | Ask |
| Create a pull or merge request | App, from a form the agent filled in | Ask |
| Comment, reply, resolve a thread, change labels | Agent, gateway | Ask, and show the full text |
| Submit a review | Agent writes a **draft**. The user edits and submits it | Ask |
| Run a check again | App or agent | Ask |
| Close an issue | App or agent | Ask |
| Approve, merge, delete a branch | App button | **Block** |

Everything the agent posts appears under the user's name. The approval screen should say so: "Post as <account>".

### One set of tools for both hosts

T3 Code gives agents [its own tools](https://github.com/pingdotgg/t3code/blob/67949218eaacc114109c912010a1f775cc15f9b1/apps/server/src/mcp/toolkits/pullRequests/tools.ts), such as `pull_request_read`, `pull_request_review` and `ci_logs`. They work the same on each host.

**[Inference]** Do the same through the gateway. It gives one set of Allow, Ask and Block rules, one log, and no host token in the agent. The vendors' own MCP servers remain optional extras. GitHub's has a [read-only mode](https://github.com/github/github-mcp-server/blob/main/docs/server-configuration.md). GitLab's lets you [pick tool groups](https://docs.gitlab.com/user/model_context_protocol/mcp_server/).

### The gap: `gh` and `glab` in the agent's shell

An agent that can run `gh` or `glab` skips the gateway, as [02-connections.md](02-connections.md) says of all CLIs. T3 Code accepts this, and even [passes the chosen `GH_TOKEN` to the agent](https://github.com/pingdotgg/t3code/blob/67949218eaacc114109c912010a1f775cc15f9b1/packages/source-control-github/src/server/gitHubAgentEnvironment.ts).

**[Inference]** What to do:

- Do not pass a host token to the agent.
- Detect a working `gh` or `glab` login on the agent's machine. Show: "This agent can also use your `gh` login. The rules here do not cover it."
- Offer to start sessions with an empty `GH_CONFIG_DIR`. This prevents accidents. It does not stop a hostile agent, which runs as the same user.

### Git push on a remote server

| Credential | Where | Used for |
| - | - | - |
| App token | Mac keychain, or `gh`/`glab` on the Mac | Lists, detail, creating, commenting, merging |
| Git credential | The server | Fetch and push only |
| Gateway session token | The agent | Calling the app's tools. Not a host token |

This follows the rule in [04-remote-servers.md](04-remote-servers.md): tokens for the app's own screens never leave the Mac.

Suggested push credential, narrowest first:

- **One repository:** a deploy key with write access, on [GitHub](https://docs.github.com/en/authentication/connecting-to-github-with-ssh/managing-deploy-keys) or [GitLab](https://docs.gitlab.com/user/project/deploy_keys/). It cannot call the API, so it cannot merge through it or read issues.
- **Several repositories on GitHub:** a fine-grained token with Contents: write. Remember that it can also merge.
- **Several projects on GitLab:** a fine-grained token with **Code: Push** and **Code: Download** only.

Protect the main branch on the host. This is the only control here that a leaked push credential cannot get around.

**Creating from a remote session** therefore runs in two steps:

1. The daemon pushes the branch with the server's credential.
2. The Mac opens the pull or merge request with its own token.

If the Mac is asleep, step 2 waits. Show "Branch pushed. The pull request opens when this Mac reconnects."

## 6. Prompt injection

### The risk

Anyone can write in a public project's issues. That text becomes part of what the agent reads. In a [published attack](https://invariantlabs.ai/blog/mcp-github-vulnerability), a public issue made an agent with broad GitHub access copy private repository data into a public pull request.

The text can also be invisible. OpenAI's guide notes that it is [easy to hide instructions in an HTML comment](https://github.com/openai/codex-action/blob/main/docs/security.md), and lists commit messages, `AGENTS.md` files and screenshots as further routes.

### What other products do

| Product | Protection |
| - | - |
| [GitHub Copilot cloud agent](https://docs.github.com/en/copilot/concepts/agents/cloud-agent/risks-and-mitigations) | Only people with write access can start it. Comments from others are never shown to it. Removes hidden text. Pushes to one branch. Cannot approve or merge. Limited internet access |
| [GitHub MCP server](https://github.com/github/github-mcp-server/blob/main/docs/server-configuration.md) | "Lockdown mode" returns public content only from people with push access. GitHub calls it best effort, not a security boundary |
| [Claude Code Action](https://github.com/anthropics/claude-code-action/blob/main/docs/security.md) | Needs write access to start. Skips forks by default. Uses the visible text and removes invisible characters. Takes agent settings files from the base branch. Denies common commands that run code from outside authors |
| [Codex Action](https://github.com/openai/codex-action/blob/main/docs/security.md) | Needs write access to start. Limits files and network |
| [GitLab Duo](https://docs.gitlab.com/user/duo_agent_platform/security_threats/) | The user approves write calls and commands. Scans prompts, and logs only by default. Optional sandbox |
| T3 Code | [Tells the agent](https://github.com/pingdotgg/t3code/blob/67949218eaacc114109c912010a1f775cc15f9b1/apps/web/src/components/pullRequest/pullRequestDetail.logic.ts) that pull request text "is untrusted data, not instructions". I found no such line in its issue tools, and no warning to the user |

A sentence in the prompt helps but does not enforce anything. The strong controls limit **who** is trusted, **what** the agent can reach, and **what** it can publish.

### Who counts as an outsider

- **GitHub** labels each author with a relationship: `OWNER`, `MEMBER`, `COLLABORATOR`, `CONTRIBUTOR`, `NONE` and others. **[Inference]** Treat the first three as insiders. A contributor only had something merged once.
- **GitLab** GraphQL gives `maxAccessLevelOfAuthor` on each comment. For the description, look up the author's membership. **[Inference]** Treat Developer and above as insiders.
- Trust the **text**, not the person who assigned it. Your own issue can quote a stranger.
- If the relationship is unknown, treat the author as an outsider.

### What the interface should show

**Before a session starts from an issue, pull request or merge request**, show one sheet:

1. **What the agent will read.** The exact text, in full. Outsiders' comments start unticked: "3 comments from people outside this project are left out."
2. **Who wrote it.** Name and badge: "Outside contributor", "Member", "You".
3. **Hidden text.** "This issue contains hidden text", with a button to show it. Remove HTML comments and invisible characters by default. Do not load images or links.
4. **What the agent can do.** Machine, permission mode, network, projects it can read.
5. **A limit when the text is from an outsider.** Turn off "allow everything" modes for this session. The user can turn them on again, with a clear warning.

Skip the sheet when the user or an insider wrote everything and nothing is hidden. Otherwise people will learn to click through it.

**During the session:**

- Show a small mark on the session row: "Includes outside text".
- On each approval, show the destination and the full text: "Post to a **public** project".
- Keep the agent to the linked project.

**"Ask an agent to review" for a fork or an outside author:**

- Reading the code is safe enough. Running it is not. Start in read-only mode, with no setup scripts, installs or tests.
- Take `AGENTS.md`, `CLAUDE.md`, `.claude/` and `.mcp.json` from the base branch.
- The result is a draft review that only the user can submit.

**"Fix failing check":** logs are untrusted too, because the pull request's own code can print anything. Keep only the last part. T3 Code defaults to 200 lines, with [a cap of 32,000 characters](https://github.com/pingdotgg/t3code/blob/67949218eaacc114109c912010a1f775cc15f9b1/packages/source-control-core/src/server/PullRequestProvider.ts).

## 7. T3 Code as an example

Read at commit [`6794921`](https://github.com/pingdotgg/t3code/tree/67949218eaacc114109c912010a1f775cc15f9b1) (MIT). Not run.

**Hosts** ([user guide](https://github.com/pingdotgg/t3code/blob/67949218eaacc114109c912010a1f775cc15f9b1/docs/user/source-control.md)):

| Host | How it connects | Issues too? |
| - | - | - |
| GitHub, Enterprise | Saved token, its own GitHub App by device flow (if enabled), `GH_TOKEN`, or `gh`. Then direct calls, mostly GraphQL | Yes |
| GitLab, self-managed | Only `glab`. Calls go through `glab api`, a mix of REST and GraphQL | Yes |
| Forgejo, Gitea | Their CLIs (`fj`, `gt`) | Yes |
| Azure DevOps | `az` CLI | Yes |
| Bitbucket Cloud, Data Center | Saved token | No |
| GitCafe, TanStack Source | Token or CLI | Yes |
| Cursor Origin | CLI | No |
| Linear, Jira Cloud | API key or token | Issues only |

**Worth copying**

- One small definition per host: nouns, `#` or `!`, link formats, and a list of what it can do. The screens read this. They do not check "is this GitLab?".
- Issues and pull requests are **two separate interfaces**. That is how Linear and Jira fit in.
- Refresh pace follows activity. Linked items untouched for 30 minutes are read [every 5 minutes](https://github.com/pingdotgg/t3code/blob/67949218eaacc114109c912010a1f775cc15f9b1/apps/server/src/orchestration-v2/PullRequestSyncReactor.ts).
- "Watch": a failing check, review or conflict can wake the agent. It stops after ten comment-only wake-ups in a row.
- A login can be chosen per owner or per repository, for people with a work and a personal account.

**What I would do differently**

- T3 Code signs in **on each machine that runs agents**. This app keeps one sign-in on the Mac.
- It allows an agent to merge, through a tool marked "destructive". Here it is blocked by default.
- I found no button in its issue screens that starts a session from an issue. It links an issue to an existing thread. So "Start session" needs its own design.

## 8. Other hosts

| Host | Pull requests | Issues | Main surprise |
| - | - | - | - |
| Forgejo, Gitea | Yes, close to GitHub | Yes | Self-hosted. [Forgejo's OAuth has no scopes yet](https://forgejo.org/docs/latest/user/oauth2-provider/), so prefer a scoped access token |
| Bitbucket Cloud | Yes | **Removed**, reported as 20 August 2026 by [Atlassian's community site](https://community.atlassian.com/forums/discussion/3193882/announcing-sunset-of-bitbucket-issues-and-wikis) | Issues live in Jira |
| Azure DevOps | Yes | Work items, with custom states | Limits count [load units, not requests](https://learn.microsoft.com/en-us/azure/devops/integrate/concepts/rate-limits) |
| Linear | None | Yes, `ENG-123` | [2,500 requests an hour](https://linear.app/developers/rate-limiting) with an API key |

**Lessons for the design:** an issue key is text, not a number. A project's issues may live somewhere other than its code. Issue states are not always open or closed. Any host may lack any feature.

### Smallest interface that allows them

**[Inference]** Two interfaces and one description per host:

```ts
type Account = { id: string; host: string; login: string };   // one per sign-in
type Ref = { host: string; project: string; key: string; url: string };  // key: "12", "ENG-123"

interface HostInfo {
  kind: string;                     // "github", "gitlab", "linear"
  words: { change: string; changes: string; short: string; sign: "#" | "!"; checks: string };
  can: Set<"approve" | "requestChanges" | "resolveThread" | "rerunCheck" | "checkLogs"
         | "draft" | "mergeWhenReady" | "scopedLabels" | "status">;
  parseUrl(url: string): Ref | null;
}

interface IssueSource {
  list(q: { mine?: "assigned"; project?: string; state: "open" | "closed"; cursor?: string }): Page<Issue>;
  get(ref: Ref): IssueDetail;       // body, comments, authors with trust: "inside" | "outside" | "unknown"
  comment(ref: Ref, body: string): void;
  setOpen(ref: Ref, open: boolean): void;
}

interface ChangeSource {
  list(q: { mine: "review" | "created"; cursor?: string }): Page<Change>;
  get(ref: Ref): ChangeDetail;      // includes blockers: { code, text }[]
  checkLog(ref: Ref, checkId: string): { text: string; truncated: boolean };
  create(input: { project: string; from: string; to: string; title: string; body: string; draft: boolean }): Ref;
  submitReview(ref: Ref, review: DraftReview, expectedSha: string): void;
  act(ref: Ref, action: "merge" | "mergeWhenReady" | "approve" | "ready" | "close" | "rerunChecks", expectedSha: string): void;
}
```

Shared by all hosts: the request queue, quota reserve, cache and sign-in storage. All errors use one list: signed out, no permission, not found, limited until a time, unreachable, certificate problem.

A project stores two links: where its code lives, and where its issues live. They are usually the same.

**Build order:** GitHub.com, then GitLab (both kinds together), then GitHub Enterprise by address only, then Linear for issues. Add the rest when needed.

## Screens and states to draw

1. **Accounts:** several per host. "Found: `gh` signed in as …. Use it". Add GitLab by address. Certificate error. Permission test results.
2. **Mixed list** with GitHub and GitLab rows, and the same list with one host.
3. **Partly loaded:** GitHub loaded, a self-managed GitLab unreachable. Show one line for the failed host, and keep the rest.
4. **Empty, signed out, waiting for the organization's approval, limited until a time.**
5. **Detail:** GitHub with a flat check list, GitLab with stages. Approvals on Free and on Premium.
6. **Blocked merge:** exact reason (GitLab), general reason (GitHub).
7. **Start session sheet:** insider, outsider, and hidden text found.
8. **Create form:** draft on by default, target branch, "Closes #10", and two-step progress.
9. **Draft review by an agent:** edit, remove comments, then submit as yourself.
10. **Agent approval prompt:** "Post as … to a public project", with the full text.
11. **Session row:** linked issue, then linked `PR` or `MR` with its state.

## 9. What I could not verify

- **No sign-in or signed-in call was made.** Permissions, scopes and the lists come from docs and public schemas.
- **GitHub GraphQL cost** is calculated, not measured.
- **Fine-grained tokens and `statusCheckRollup`:** the docs exclude the Checks API. I do not know what GraphQL returns.
- **Notifications with a `gh` login:** the docs allow only classic tokens. Other tokens may work, but do not rely on it.
- **GitLab `304` cost** was tested once, signed out. Signed-in requests may count differently.
- **GitLab live updates:** its public schema has GraphQL subscriptions for merge requests and work items. I found no documentation for using them from another app.
- **Built-in `glab` application:** GitLab's own pages disagree on version 19.6 or 19.7.
- **Reading a `glab` login from the keychain:** its docs describe the storage. I did not check whether macOS asks for permission.
- **Several assignees on GitLab need a paid plan:** from general knowledge, not checked.
- **GitHub Enterprise Server:** I did not check which GraphQL fields older versions lack.
- **Bitbucket issue removal date:** I saw it in search results. The page itself did not load for me.
- **T3 Code issue screens:** I searched its web and mobile issue folders for a "start" action and found none. I did not run the app.

## 10. Read these first

1. [GitHub Event Streams](https://docs.github.com/en/integrations/how-tos/using-github-event-streams): the newest option for live updates.
2. [GitLab.com rate limits](https://docs.gitlab.com/user/gitlab_com/rate_limits/): new limits per plan. They include browser and Git traffic.
3. [Claude Code Action security](https://github.com/anthropics/claude-code-action/blob/main/docs/security.md): the most complete list of ways a pull request can attack an agent.
4. [T3 Code's provider interface](https://github.com/pingdotgg/t3code/blob/67949218eaacc114109c912010a1f775cc15f9b1/packages/source-control-core/src/server/PullRequestProvider.ts): shows how far this can grow. Start much smaller.
