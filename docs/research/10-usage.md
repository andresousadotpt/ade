# What a Usage screen can honestly show

Snapshot date: 2026-12-31. Read [01-acp.md](01-acp.md) and [04-remote-servers.md](04-remote-servers.md) first. This report builds on their design: one daemon per machine starts the agents over ACP and owns the event log.

How to read this report:

- Statements with a source link come from that source.
- **[Inference]** marks my own conclusion or recommendation.
- **Measured**: a count the model provider returned. **Estimate**: calculated by the agent or by us. **Provider figure**: the provider's own account number, as fresh as the last read.
- **Stable** and **draft** describe the ACP v1 schema. Draft messages can change.
- No agent was installed or run, and no local agent logs or credentials were read. Section 10 lists what I could not verify.

| Repo | Commit read |
| --- | --- |
| [agent-client-protocol](https://github.com/agentclientprotocol/agent-client-protocol) | `be49d122` |
| [claude-agent-acp](https://github.com/agentclientprotocol/claude-agent-acp) | `02127c53` (0.120.1) |
| [codex-acp](https://github.com/agentclientprotocol/codex-acp) | `558cc0e2` (2.18.0) |
| [codex](https://github.com/openai/codex) | `cfbdbdcc` |
| [opencode](https://github.com/anomalyco/opencode) | `a90d7121` |
| [gemini-cli](https://github.com/google-gemini/gemini-cli) | `4b0312cc` |
| [cline](https://github.com/cline/cline) | `9989d143` |
| [ccusage](https://github.com/ccusage/ccusage) | `239c9827` |
| [t3code](https://github.com/pingdotgg/t3code) | `67949218` |

## 0. Summary

1. **Tokens can be measured. Dollars are nearly always an estimate.** Claude Code calls its own cost field a [client-side estimate, not authoritative billing data](https://code.claude.com/docs/en/agent-sdk/cost-tracking). Call the number **"API-price estimate"**, never "Cost", "Spent" or "Bill".
2. **Plan limits are the most useful numbers, and two agents send them over ACP:** Claude and Codex, through the draft [`quota/status`](https://agentclientprotocol.com/rfds/quotas-and-limits). They are the provider's own figures. Always show when they were read.
3. **Coverage is uneven.** Claude and Codex are good, OpenCode is fair, Gemini sends tokens only, Cline sends nothing. For Cursor and Copilot I could not verify what arrives.
4. **The daemon must record usage as it happens.** Draft `token_usage` messages have no ID and are [never replayed](https://agentclientprotocol.com/rfds/token-usage). Claude Code and Gemini CLI delete local history after 30 days by default. What the daemon misses may be gone.
5. **"No price" and "not reported" are not zero.** Show tokens without a price as such, and list what a total leaves out.
6. **Count each thing once.** Claude's and OpenCode's session cost already includes child agents. Resumed and forked sessions can carry old totals. Several servers can share one account, so never add up limit percentages.
7. **Do not call private endpoints with an agent's stored login.** Google forbids it in writing. Anthropic forbids collecting or passing on Claude.ai credentials. Ask the running agent instead.
8. **A yearly summary needs our own ledger**, started now. It needs counts and times only, no prompt text.

### What each agent gives us

| Agent | Tokens over ACP | Cost over ACP | Plan limits over ACP | On the screen |
| --- | --- | --- | --- | --- |
| **Claude Agent** | Per call, with model (draft) | Yes, estimate | Yes (draft), once a session is live | Everything |
| **Codex** | Per call, no model (draft) | No | Yes (draft), before any session | Everything; we price it |
| **OpenCode** | Per prompt, without child agents | Yes, estimate | No | Tokens and estimate |
| **Gemini CLI** | Per prompt, split by model | No | No | Tokens; we price it |
| **Copilot CLI** | Not verified | Not verified | [No](https://agentclientprotocol.com/rfds/quotas-and-limits) | "Not reported", or GitHub's billing API with the user's token |
| **Cursor** | Not verified | Not verified | [No](https://agentclientprotocol.com/rfds/quotas-and-limits) | "Not reported", with a link to its dashboard |
| **Cline** | No, the adapter drops it | No | No | "Not reported" |

## 1. What ACP carries

| Message | Status | What it means | Trap |
| --- | --- | --- | --- |
| [`usage_update`](https://agentclientprotocol.com/protocol/v1/prompt-turn#session-usage-updates) `used`, `size` | Stable | Tokens in the context window now, and its size | Not tokens consumed. It drops after compaction. Use it only for the context meter |
| `usage_update` `cost` | Stable, optional | Running cost of the session, [child sessions included](https://agentclientprotocol.com/rfds/subagents#cost-covers-descendant-sessions) | Do not add up updates or add the children |
| [`token_usage`](https://agentclientprotocol.com/rfds/token-usage) | Draft | Measured tokens of a completed call, on the session that made it | No ID, time, provider or price. Internal calls such as titles can be missing |
| [`cumulativeUsage`](https://agentclientprotocol.com/rfds/token-usage) | Draft | Running token total, children included, optionally by model | A lower value means a reset. Do not add it to `token_usage` |
| `usage` on the prompt response | Draft, being replaced | One prompt, but agents filled it differently | Fallback only, with one rule per agent |
| [`quota/status`](https://agentclientprotocol.com/rfds/quotas-and-limits), `quota/status_update` | Draft | Account limits: percent used, window, reset time, credits | No timestamp and no account ID. An empty list means "no quota known", not 0% |
| Error `-32003` | Draft | The prompt failed on a quota | The reset time is optional |

To get per-call tokens on v1, the daemon must send `clientCapabilities.session.tokenUsage: {}`.

**Name trap:** some adapters send `_meta.quota` on a prompt response. It holds [token counts, not plan limits](https://agentclientprotocol.com/rfds/quotas-and-limits).

In `token_usage`, input includes cached tokens and output includes reasoning. Do not add those parts again.

## 2. Each agent in detail

### Claude Agent

| | |
| --- | --- |
| **Over ACP** | [Session cost in USD at the end of a turn](https://github.com/agentclientprotocol/claude-agent-acp/blob/02127c531ec94d1bc0ee4023a7af9951a904fba5/src/v1/acp-agent.ts#L6559-L6576), context, tokens per call with model, and a [running total](https://github.com/agentclientprotocol/claude-agent-acp/blob/02127c531ec94d1bc0ee4023a7af9951a904fba5/README.md). Compaction and titles appear only in the running total |
| **Plan limits over ACP** | [5-hour, 7-day, weekly per model, and extra usage](https://github.com/agentclientprotocol/claude-agent-acp/blob/02127c531ec94d1bc0ee4023a7af9951a904fba5/src/quota-status.ts). The first reading needs a live session |
| **Local logs** | `~/.claude/projects/<project>/<session>.jsonl`; `CLAUDE_CONFIG_DIR` moves it. [Deleted after 30 days by default](https://code.claude.com/docs/en/claude-directory#cleaned-up-automatically) |
| **Official usage API** | Organizations only (Admin key). I found none for one subscriber. The documented [status line data](https://code.claude.com/docs/en/statusline) has the 5-hour and 7-day percentages on paid plans |
| **Measured** | Tokens |
| **Estimate** | Dollars, from a [price table bundled with the client](https://code.claude.com/docs/en/agent-sdk/cost-tracking) |
| **Provider figure** | Limit percentages and reset times |

- On Pro, Max and Ultra, Anthropic says the [`Estimated cost` figure isn't your bill](https://code.claude.com/docs/en/costs).
- A resumed or forked session [starts from the earlier total](https://code.claude.com/docs/en/agent-sdk/cost-tracking). `/clear` restarts it.
- The adapter reads limits through an SDK call whose name contains `EXPERIMENTAL_MAY_CHANGE`. Expect it to break some day.

### Codex

| | |
| --- | --- |
| **Over ACP** | [Context, and tokens per call](https://github.com/agentclientprotocol/codex-acp/blob/558cc0e297894c536bd3fac80122b25a6bcb5d6e/docs/token-usage.md). **No cost, no running total, no model name.** One update can cover several calls |
| **Plan limits over ACP** | [Each limit's windows, credit balance and monthly spend cap](https://github.com/agentclientprotocol/codex-acp/blob/558cc0e297894c536bd3fac80122b25a6bcb5d6e/docs/account-quota.md), before any session is open |
| **Local logs** | `~/.codex/sessions/**/rollout-*.jsonl`, some compressed as `.zst`, and `archived_sessions/`; `CODEX_HOME` moves it. No cost stored. I found no deletion by age |
| **Official usage API** | The [Codex app server](https://learn.chatgpt.com/docs/app-server): `account/rateLimits/read`, and `account/usage/read` for daily account tokens. ChatGPT sign-in only for the second |
| **Measured** | Tokens |
| **Estimate** | Dollars (ours). The model too, if we take it from the session's selected model |
| **Provider figure** | Limits, credits, account daily tokens |

- Label windows by their length, not by `primary` and `secondary`. The first can be weekly. OpenAI says [Pro plans currently have no five-hour limit](https://learn.chatgpt.com/docs/pricing).
- `account/usage/read` covers the whole account, so it cannot be split by project or server. Never add it to our own tokens.

### OpenCode

| | |
| --- | --- |
| **Over ACP** | [Context and session cost in USD, child sessions included](https://github.com/anomalyco/opencode/blob/a90d7121ba3a903317386641cd76447a3810ca51/packages/cli/src/acp/turn.ts#L512-L540), once per prompt. Token counts per prompt exclude child sessions |
| **Plan limits over ACP** | No. A quota failure arrives as an error |
| **Local logs** | `~/.local/share/opencode/opencode.db` (v2), older versions as JSON files. Tokens and cost per message. Retention not found |
| **Official usage API** | Only for the OpenCode Go plan: a [documented endpoint](https://opencode.ai/docs/console/go/) with 5-hour, weekly and monthly percentages, using the user's own key |
| **Measured** | Tokens |
| **Estimate** | Dollars, from its model catalogue |

- **A cost of 0 does not mean free.** With a ChatGPT login OpenCode [clears the prices](https://github.com/anomalyco/opencode/blob/a90d7121ba3a903317386641cd76447a3810ca51/packages/core/src/plugin/provider/openai.ts#L297-L308), and an unknown model has none. Treat 0 with tokens as "no price from OpenCode" and price it ourselves if the model is known.

### Gemini CLI

| | |
| --- | --- |
| **Over ACP** | [Context after each reply](https://github.com/google-gemini/gemini-cli/blob/4b0312ccb8e66991d2d927894b1baf2eaf4c3268/packages/cli/src/acp/acpSession.ts#L532-L553), tokens per prompt, and a split by model in `_meta.quota`. No cost, no limits |
| **Local logs** | `~/.gemini/tmp/*/chats/`. [Deleted after 30 days by default](https://github.com/google-gemini/gemini-cli/blob/4b0312ccb8e66991d2d927894b1baf2eaf4c3268/docs/cli/session-management.md) |
| **Official usage API** | None found for one user |
| **Measured** | Tokens |
| **Estimate** | Dollars (ours) |

- The CLI knows its daily limits per model but does not send them over ACP. Google says using third-party software to access the services behind Gemini CLI [is a violation of its terms](https://github.com/google-gemini/gemini-cli/blob/4b0312ccb8e66991d2d927894b1baf2eaf4c3268/docs/resources/tos-privacy.md) and can end in suspension. So do not fetch the limits with its login.
- Since 18 June 2026 the [README](https://github.com/google-gemini/gemini-cli/blob/4b0312ccb8e66991d2d927894b1baf2eaf4c3268/README.md) sends free and Google AI Pro/Ultra users to Antigravity CLI. Gemini CLI remains for Code Assist Standard/Enterprise and paid API keys.

### GitHub Copilot CLI

| | |
| --- | --- |
| **Over ACP** | The [ACP docs](https://docs.github.com/en/copilot/reference/copilot-cli-reference/acp-server) do not describe usage messages. They mention a `/usage` command that returns text |
| **Local logs** | `~/.copilot/session-state/<id>/events.jsonl`, with a usage record per call. Deleted by the user; I found no automatic deletion |
| **Official usage API** | Yes: [`GET /users/{username}/settings/billing/ai_credit/usage`](https://docs.github.com/en/rest/billing/usage), up to 24 months back, by model. Only for a plan the user bought personally |
| **Provider figure** | Credits and net amount from GitHub. **The only individual plan here with a real billing API** |

- Plans use [AI credits: 1 credit is $0.01, reset at 00:00 UTC on the 1st](https://docs.github.com/en/copilot/concepts/billing-and-usage/individuals/billing).
- Billing covers the whole account, so it cannot be filtered by server, project or session.

### Cursor

| | |
| --- | --- |
| **Over ACP** | Not verified. Closed source, and the docs do not describe usage messages |
| **Plan limits** | [One weekly pool, or two monthly pools on older plans](https://docs.grok.com/build/agents-window/help/models-and-usage/usage-limits.md). Shown on [its dashboard](https://grok.com/dashboard/usage) |
| **Official usage API** | Enterprise teams only. None found for one user |

- T3 Code reads limits from an [undocumented dashboard service](https://github.com/pingdotgg/t3code/tree/67949218eaacc114109c912010a1f775cc15f9b1/packages/provider-cursor/src/server). Do not copy this. Link to the dashboard.

### Cline

| | |
| --- | --- |
| **Over ACP** | [Nothing. The adapter discards usage](https://github.com/cline/cline/blob/9989d14323e87ca176c90916100e9437751b9129/apps/cli/src/acp/session-updates.ts#L38-L39) |
| **Local logs** | `~/.cline/data/sessions/<id>/<id>.messages.json`, with tokens and cost. Retention not found |
| **Usage API** | Its own code calls [`/balance` and `/usages`](https://github.com/cline/cline/blob/9989d14323e87ca176c90916100e9437751b9129/sdk/packages/core/src/account/cline-account-service.ts#L119-L129) for a Cline account. I found no public docs for them |

- **[Inference]** The best fix is a small upstream change to send `usage_update`. Until then, use the opt-in log import (section 5) or "Not reported".

## 3. Dollars

### How others label the number

| Product | Wording |
| --- | --- |
| Claude Code | ["Estimated cost"](https://code.claude.com/docs/en/costs), with "isn't your bill" for subscribers |
| ccusage | ["Not a billing statement"](https://github.com/ccusage/ccusage/blob/239c98271d2ee6ba06cfbefbf3bbf8e9c7a1b3ab/docs/guide/cost-modes.md); does not fetch invoices or subscription charges |
| T3 Code | ["Costs estimate API prices and can differ from your bill"](https://github.com/pingdotgg/t3code/blob/67949218eaacc114109c912010a1f775cc15f9b1/docs/user/usage.md); headline says "API estimate" |

**[Inference]** Use the same words for API-key users. Their figure is closer to the bill but still misses discounts, taxes, regional prices and some tool fees.

### Where prices come from

ccusage and T3 Code use [LiteLLM's public price file](https://github.com/BerriAI/litellm/blob/main/model_prices_and_context_window.json). ccusage and OpenCode use [models.dev](https://models.dev). Both T3 Code and ccusage accept user overrides. I compared Claude Opus 5.6 and Haiku 5.5 with [Anthropic's price page](https://platform.claude.com/docs/en/about-claude/pricing): both catalogues matched on the prices they list, but **models.dev has no 1-hour cache-write price**. LiteLLM does.

### Rules that change the result

| Topic | Fact | Rule for us |
| --- | --- | --- |
| **Cache reads** | Anthropic's default is 0.1x input, but [0.05x on Opus 5.6 and Sonnet 5.6](https://platform.claude.com/docs/en/about-claude/pricing) | Use each model's price, never a fixed discount |
| **Cache writes** | Anthropic charges [1.25x input for 5 minutes and 2x for 1 hour](https://platform.claude.com/docs/en/about-claude/pricing) | ACP does not say which one was used. Prefer Claude's own cost |
| **Long context** | Over 272,000 input tokens, OpenAI's [long rate covers the whole request](https://developers.openai.com/api/docs/pricing). Claude Haiku 5.5 has a [similar step at 100,000](https://platform.claude.com/docs/en/about-claude/pricing) | Decide per call. A daily total cannot tell you |
| **Speed and region** | Fast modes and some regions cost more | Mark as approximate if the agent does not report them |
| **Price changes** | Old usage should keep its old price | Store the price version with each row |
| **Unknown model** | ccusage counts it as 0 but [flags it](https://github.com/ccusage/ccusage/blob/239c98271d2ee6ba06cfbefbf3bbf8e9c7a1b3ab/docs/guide/cost-modes.md). T3 Code marks it [`unpriced`](https://github.com/pingdotgg/t3code/blob/67949218eaacc114109c912010a1f775cc15f9b1/packages/contracts/src/usage.ts#L39) | "No price", tokens still counted, "Set price" action. Never guess from a similar name |

**[Inference] Which cost wins:**

1. The agent's own cost, when it is above 0. Use the change since the last value.
2. Otherwise our price for a known model.
3. Otherwise "No price".

An agent's cost has no split by model. To fill the Model tab, divide it in proportion to our own price for each model's tokens. Then every tab adds up to the same total.

## 4. Plan limits

| Agent | Clean route | Avoid |
| --- | --- | --- |
| **Claude** | `quota/status` from the running adapter | Reading its stored login to call the usage endpoint |
| **Codex** | `quota/status`, or the documented app server | Calling ChatGPT's private endpoint directly |
| **OpenCode Go** | Documented endpoint with a key the user pastes | Taking the key from OpenCode's files |
| **Copilot** | GitHub billing API with the user's own token | |
| **Gemini** | None | Its login with Google's internal service (forbidden) |
| **Cursor** | Link to its dashboard | Undocumented dashboard service |
| **Cline** | None documented | |

For Claude, Anthropic's [terms page](https://code.claude.com/docs/en/legal-and-compliance#authentication-and-credential-use) says developers may not collect, store or pass on Claude.ai credentials or session tokens. **[Inference]** Reading the login file would cross that line. Asking the unmodified agent, which the user signed in, does not.

**[Inference] Display rules:**

- Always show the reading's age. After 15 minutes, add "may be out of date".
- When the reset time has passed and there is no new reading, show "Reset at 18:00 · not checked since", not the old percentage and not 0%.
- Limits belong to the **account**. They include use on other devices and in other apps, so they do not follow the period, project or server filter.
- Two servers on one account show one card, with the newest reading. `quota/status` has no account ID, and Codex says the names in [`auth/status` are for display only](https://github.com/agentclientprotocol/codex-acp/blob/558cc0e297894c536bd3fac80122b25a6bcb5d6e/docs/auth-status.md). So match on them when present and let the user merge or split cards.
- Do not turn tokens into "percent of plan". ccusage's [5-hour blocks](https://github.com/ccusage/ccusage/blob/239c98271d2ee6ba06cfbefbf3bbf8e9c7a1b3ab/docs/guide/blocks-reports.md) are guesses from timestamps with an assumed token limit.

## 5. Counting correctly

**[Inference]** Each daemon keeps a small usage ledger, separate from chat history, so that deleting a chat does not change past totals. The app reads and merges the ledgers.

One row per reported call or prompt:

| Group | Fields |
| --- | --- |
| **Where** | Server ID, project ID, agent, session ID, parent session ID |
| **When** | UTC time the daemon received it (ACP sends none) |
| **What** | Model, and whether the agent reported it or we took it from the session setting |
| **Tokens** | Uncached input, cache read, cache write, output, reasoning. Empty means not reported |
| **Money** | Amount, currency, source (agent, our price, no price), price version |
| **Origin** | Run in this app, or imported from a log |

| Problem | What goes wrong | Rule |
| --- | --- | --- |
| **Child agents** | Session cost includes them; `token_usage` arrives on the child | Cost from the root session only. Tokens from each session once. Show children inside their parent |
| **Resumed session** | Claude's total starts at the old value | Continue from the last stored value. With none, the first value is only a baseline |
| **Forked session** | A fork can [start from its parent's total](https://agentclientprotocol.com/rfds/token-usage) or copy its history | Baseline is the parent's total at the fork |
| **Total goes down** | Restart or `/clear` | Treat it as a reset, never as negative usage |
| **Daemon was down** | Missed calls cannot be fetched again | Use the running total for the gap and mark the day "partial" |
| **Turn past midnight** | Cost arrives when the turn ends | Tokens go to the hour they arrived, cost to the hour the turn ended |
| **Time zones** | A fixed offset breaks when clocks change | Store UTC. Group by the viewer's named zone, as [T3 Code does](https://github.com/pingdotgg/t3code/blob/67949218eaacc114109c912010a1f775cc15f9b1/packages/contracts/src/usage.ts) |
| **Several servers** | Two servers can read the same shared home folder | Ledgers cannot overlap. For imports, identify the physical folder and count it once, as [T3 Code does](https://github.com/pingdotgg/t3code/blob/67949218eaacc114109c912010a1f775cc15f9b1/packages/shared/src/usageMerge.ts) |
| **Server offline** | Its part goes missing | Keep the last synced rows and say "homelab: data up to 14:10". Never show zero |
| **Deleted logs** | Old days shrink | The ledger does not depend on agent logs |
| **Session count** | One session spans several days and models | Count distinct sessions for the period. Do not add up daily counts |

### Sessions run outside the app

ACP shows only what the daemon runs. The rest is in local logs, which also hold prompt text.

**[Inference]** Leave them out of the first version and say so: "Sessions run in this app". Later, offer an import that is off by default, per server and per agent. T3 Code also asks for [permission per provider](https://github.com/pingdotgg/t3code/blob/67949218eaacc114109c912010a1f775cc15f9b1/docs/user/usage.md). The import should:

- run in the daemon and keep counts only, never message text;
- skip calls the ledger already has. ACP calls carry no ID, so skip by the agent's own session ID and time range;
- remove copies: [repeated Claude message IDs](https://github.com/pingdotgg/t3code/blob/67949218eaacc114109c912010a1f775cc15f9b1/apps/server/src/provider/Drivers/claudeUsage.ts#L18-L22), and [parent history replayed in Codex forks, and archived sessions](https://github.com/ccusage/ccusage/blob/239c98271d2ee6ba06cfbefbf3bbf8e9c7a1b3ab/docs/guide/codex/index.md);
- show as its own line, "Outside this app", not mixed in silently.

## 6. What the screen should answer

This section, 7 and 8 are recommendations: all **[Inference]**.

| Question | Answered by |
| --- | --- |
| Can I keep working, and which limit do I hit first? | Limit cards, highest percentage first, with reset time |
| Where did it go? | Breakdown by project, session and model |
| Was something unusual? | Daily chart, and sessions marked "Unusual" |
| Which agent or model should I use less? | API-price estimate by model |
| What is missing? | Coverage line under the total |

**Leave out or make small:** lifetime tokens, streaks, rankings, lines of code, "You saved $X with your plan", and a big "cache savings" figure. Total tokens mislead because cached input dominates: 10 million cached tokens can cost less than 1 million new ones. Always split tokens into new input, cached input and output.

### Alerts

| Alert | Default | Note |
| --- | --- | --- |
| Near a limit | 80% and 95%, or when the agent reports a warning | Once per window |
| Limit reached | On | Give the reset time and offer another agent |
| Expensive session | Above 3x the median session of that agent over 30 days, **and** above $5 | Needs at least 20 sessions. The user can change both |
| Context nearly full | 90%, inside the chat only | Not a notification |
| Missing data | Badge on this screen only | Server not synced, or a model has no price |

Do not predict when a limit will be reached in the first version. Other devices use the same limit, so the forecast would often be wrong.

## 7. Layout at 1128 px

12 columns of 72 px with 24 px gaps make exactly 1128 px.

```text
+--------------------------------------------------------------------------+
| Usage                                              [24 h|7 d|30 d|90 d]  |  row 1
| [All servers v] [All agents v] [All projects v]    [Estimate | Tokens]   |  row 2
+--------------------------------------------------------------------------+
| PLAN LIMITS   Whole account, including use outside this app              |
| [ Claude            ] [ Codex             ] [ OpenCode            ]      |  3 x 360 px
+--------------------------------------------------------------------------+
| API-price estimate | New input + output | Cached input | Sessions        |  4 x 264 px
| Coverage: 3 of 4 servers up to date · Cline does not report usage        |
+--------------------------------------------------------------------------+
| Daily chart, stacked by agent                              280 px high   |  1128 px
+--------------------------------------------------------------------------+
| [Project] [Session] [Model] [Day]                                        |
| Name            Agent      New in + out   Cached   Estimate   Share      |
+--------------------------------------------------------------------------+
```

- **Limits come first and ignore the filters.** Say so in the heading, or people will think the filters are broken.
- **Four numbers at most.** The estimate is the largest.
- **Chart:** one bar per day, or per hour for 24 h. With a 48 px axis, 90 days leave 12 px per bar. Use the same agent colours everywhere. Mark partial days with a pattern, not only a colour. Clicking a bar opens that day.
- **Table:** start on Project. Child sessions fold under their parent. Rows without a price show "No price" and sort last.
- **24 h** means the last 24 hours. 7, 30 and 90 days are calendar days in the viewer's zone, including today.
- With a project filter on, the cards stay but fade slightly, with "Not filtered".

### Labels

| Use | Not |
| --- | --- |
| API-price estimate | Cost, Spent, Bill |
| New input, Cached input, Output | Tokens, without a split |
| 42% used · resets 18:00 · checked 3 min ago | 58% left |
| Not reported by Cline | 0, or an empty space |
| No price | $0.00 |
| Sessions run in this app | All usage |

### Example copy

Invented data. Servers are the examples from 04-remote-servers.md.

- **Headline:** `$214.60` · "API-price estimate, last 30 days"
- **Under it:** "What these tokens would cost at API list prices. Not your bill."
- **Agents:** "Claude $148.20 · Codex $58.10 · OpenCode $8.30"
- **Limit card:** "Claude · Max" / "5-hour limit · 42% used · resets 18:00" / "Weekly limit · 71% used · resets Mon 09:00" / "Checked 3 min ago on hetzner-1"
- **No reading yet:** "Limits appear after you start a Claude session."
- **API key:** "This account reports no plan limits."
- **Unsupported:** "Cursor does not share limits with other apps. Open Cursor dashboard."
- **Failed read:** "Could not read limits. Last reading: 71% at 14:10. Try again"
- **Offline:** "homelab is offline. Its data ends today at 14:10."
- **No price:** "1.2M tokens are not in this estimate: no price for `model-x`. Set price"
- **Partial day:** "12 Dec is incomplete. The server was not recording for 3 h."
- **Empty:** "No usage in the last 7 days. Usage is recorded from the first session you run here."
- **Near a limit:** "Claude weekly limit: 80% used. Resets Mon 09:00."
- **Unusual session:** "This session has reached about $18 at API prices, 4x your usual Claude session."

## 8. Yearly summary

T3 Code's [yearly report](https://github.com/pingdotgg/t3code/blob/67949218eaacc114109c912010a1f775cc15f9b1/packages/shared/src/wrappedReport.ts) shows useful habits: it states the first priced day, leaves out a part when data is thin, and sends [times and counts without prompt text, titles or project names](https://github.com/pingdotgg/t3code/blob/67949218eaacc114109c912010a1f775cc15f9b1/packages/contracts/src/wrapped.ts). It also ranks people against each other. Skip that: it needs other people's data.

| Fact | Possible from the ledger? |
| --- | --- |
| Active days, sessions, busiest day, hour and month | Yes |
| Most used project, agent and model, and changes over the year | Yes. The model is missing or inferred for some agents |
| Longest turn, most agents working at once | Only if start and end times are kept |
| Share of work done by child agents | Tokens yes, where child sessions are reported |
| API-price estimate for the year | Yes, at the price on each day |
| Times a limit was reached | Only if the daemon stores limit readings and errors |
| Hours or money saved | **No.** Nothing measures this |
| Work outside the app | Only with the import, from the day it was turned on |
| The time before installing the app | Mostly no. Claude and Gemini logs reach back about 30 days |

**How long to keep data:**

| Data | Keep |
| --- | --- |
| Rows per call | 13 months, for a full year plus a margin |
| Daily totals by server, project, agent and model | Until the user deletes them. They are small |
| Limit readings | 90 days, plus every "limit reached" event |
| Session times and titles | With the session. If it is deleted, keep the counts under "Deleted session" |

**Copy for an incomplete year:** "Your 2027 so far, since 14 March."

**Privacy:** everything stays on the user's machines. The ledger holds no prompts, replies, file names or emails. The price list is a plain download that sends no usage or model names. Offer "Export" and "Delete usage history". A shared picture hides project names unless the user turns them on.

## 9. Build order

**[Inference]**

1. **Now, before the screen exists:** turn on `tokenUsage` in the daemon and write the ledger. This data cannot be recovered later.
2. Limit cards for Claude and Codex, with the near-limit alert.
3. Total, chart and breakdown for sessions run in the app.
4. Price overrides and the unusual-session alert.
5. Opt-in import, Copilot billing and OpenCode Go.
6. Yearly summary.

Keep the draft messages behind one small adapter in the daemon, because their format can change. Store the original message too.

## 10. What I could not verify

- **Cursor and Copilot over ACP.** Both are closed source and I ran neither. Record one session of each to see whether `usage_update` arrives.
- **Cline's account endpoints.** Seen in source only. I found no public docs or terms for other apps.
- **Retention for Codex, OpenCode, Copilot and Cline.** I found no automatic deletion by age. That is not proof there is none.
- **OpenAI's terms** on calling ChatGPT's private usage endpoint directly. I recommend the documented app server anyway.
- **The GitHub token permission** needed for the AI credit endpoint.
- **How close the estimates are to real invoices.** No source I read gives an error rate.
- **How often `quota/status` refreshes** in long sessions, and how it behaves on a remote server signed in with a long-lived Claude token.
- **Gemini API prices.** I did not read Google's price page.
- **Alert thresholds, the 15-minute age limit and retention periods** are my suggestions, not tested with users.

## Read this first

1. [ACP token usage draft](https://agentclientprotocol.com/rfds/token-usage): what each number means, why it is not replayed, and how agents differ. The most important source for the ledger.
2. [ACP quotas and limits draft](https://agentclientprotocol.com/rfds/quotas-and-limits): the survey table of agents, and the pool and meter format for the limit cards.
3. [Claude Agent SDK: cost tracking](https://code.claude.com/docs/en/agent-sdk/cost-tracking): why the dollar figure is an estimate, and how resume and child agents affect it.
