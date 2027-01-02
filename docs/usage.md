# Usage: contract

How much your agents worked: time, turns, tokens and cost, for each project, agent and model. Report [10](research/10-usage.md), mockups 20 and 21.

## Status

Built on 1 January 2027, and tested with the pretend agent and with a made-up year of work on two servers, whose numbers are known. Real Claude reports tokens and a cost. **Not tested yet:** what other real agents report, whether the cost is the one on the bill, and macOS.

Different from the mockups:

- **No limits of your plan.** The messages for them are still a draft in ACP. Your own limits are in [Settings](settings.md#usage-limits).
- The chart can also show tokens and time, and the lists are a table with all numbers.
- **The picture is shown before it is saved,** with a switch for the names of projects and one for the names of servers. Both are off at first.

**Nothing leaves your computers.** The numbers are in the database of each server. The app reads them from there, and nobody else gets them.

## What is counted

Each server writes one line for each turn that ended, and one for each model in it. A line has no text of yours: only the project, the session, the agent, the model, times and numbers. The lines stay when a session or a copy is deleted.

| Number | Where it comes from |
| --- | --- |
| **Turns** | ADE. From your message to the end of the work |
| **Time** | ADE. The time of a turn, without the time in which it waited for you |
| **Tokens** | The agent, with ACP's `token_usage`. From an older agent, `usage` at the end of a turn |
| **Cost** | The agent, with `cost` of ACP's `usage_update`. Agents calculate it with list prices. **It is not your bill** |

ADE has no list of prices and guesses nothing. What an agent doesn't say is **Not reported**, and never 0. A cost of 0 from an agent that used tokens is also "not reported", because agents say that when they know no price.

### Tokens

- **New input** is the input without what came from the cache. **Cached** is what was read from the cache. **Output** has the thinking in it.
- An agent that gives only a total is counted there, and its parts are not reported. When an agent says its input but nothing about the cache, all of its input counts as new.
- `usage` at the end of a turn counts only when no `token_usage` came in that turn. Agents filled it in two ways. When input and output alone make the total, the input has the cache in it. When the total is only right with the cache added, it has not. Otherwise only the total counts.
- Tokens that come between two turns belong to the last one.

### Cost

ACP gives the cost of the whole session so far. So a turn costs what was added since the last number.

- A session that goes on in a new process continues from the last number that ADE saved. Without one, the first number is only the start.
- A number that is lower than the last one means that the agent began to count from 0 again.
- Several currencies, and units such as credits, are never added up.

### Models

- The model is the one that the agent says for its tokens. When it says none, it is the one that was chosen in the session, and the page says so. Without both, it is not reported.
- A turn can use several models. The tokens stand with each of them. The turn, its time and its cost stand with the one that had the most tokens, because no agent says how the cost is divided.

### What is missing

- Work outside of ADE, and work from before ADE counted. The page says since when it counts.
- A turn that was cut off because the server ended.
- Limits of your plan. The messages for them are still a draft in ACP.

## For the app

| Request | Answer |
| --- | --- |
| `GET /usage?zone=Europe/Lisbon&days=30` | `Usage`. `days` is 1, 7, 30 or 90. With 1, it is the last 24 hours with a bar for each hour. Otherwise it is days on the calendar of the zone, with today |
| `GET /usage/year?zone=Europe/Lisbon&year=2026` | `Year` |

Phones and other servers can't read it. The app of a computer that controls the server can.

```ts
type Sum = {
  sessions: number; turns: number; ms: number
  input: number | null; cached: number | null; output: number | null; tokens: number | null   // null: not reported
  costs: { currency: string; amount: number }[]                                               // empty: not reported
}
type Usage = {
  since: number | null                                // the first line that this server has
  total: Sum
  bars: { at: number; total: Sum; agents: ({ agent: string } & Sum)[] }[]   // each hour or day, also the empty ones
  agents: ({ id: string; name: string; gaps: { tokens: number; cost: number } } & Sum)[]   // gaps: turns without a report
  projects: ({ id: string; name: string } & Sum)[]
  sessions: ({ id: string; title: string; agent: string } & Sum)[]   // at most 100: the highest cost first, then tokens, then time
  models: ({ name: string | null; chosen: boolean } & Sum)[]
}
type Year = {
  since: number | null
  days: number[]                                      // sessions on each day, from 1 January
  hours: number[]                                     // 24: turns that began in this hour
  months: number[]                                    // 12: sessions
  sessions: number; ms: number; helpers: number       // helpers: started by another agent
  agents: { id: string; name: string; sessions: number }[]
  projects: { id: string; name: string; sessions: number }[]
}
```

A session counts once in each sum, on however many days it was used.

## In the app

- While the page is open, it asks again every minute.
- A chart in the left rail opens **Usage**, for all servers or one of them. A server that can't be reached shows what it said last, and since when.
- The headline is the cost when an agent reports one, and otherwise the time. Below it stands what is missing, such as "Codex reports no cost".
- One bar for each day, with a color for each agent. It can show cost, tokens or time. An agent keeps its color. After eight agents, the others are together.
- Tables of projects, sessions, agents, models and days.
- The same agent or project on several servers is one line. They are compared by their names.
- **Year in review** is always of all servers. It has one square for each day, the busiest day, month and hour, and the agents, projects and servers. **Save as image** makes a picture on your computer. Names of projects are only in it when you turn them on, and the names of servers, too. A month with many days without a session is called days off.
