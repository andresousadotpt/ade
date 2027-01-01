# Apps and their accounts: contract

An **app** is a service or a tool that ADE works with, such as GitHub, GitLab or Linear. Apps are in **Marketplace, Apps**. This page says what they all have in common. Mockups 01, 03 and 15.

## Status

Decided on 1 January 2027. Built: the section **Marketplace** with GitHub and GitLab. The [connected apps](connected-apps.md), which give tools to agents (MCP), follow the same rules. So do the apps from the [lists of the registry](marketplace.md): each can be connected several times.

## Words

- **App:** the service. ADE has some itself. Others are added as tool servers.
- **Account:** one sign-in of an app.

## Every app can have several accounts

1. **Nothing in ADE may say "the account of this app".** The stored data, the requests and the screens always name the account.
2. The page of an app lists its accounts, each with its state, **Details**, and **Renew** when its sign-in ends. **Add account** is always there.
3. An account has a name that the user can change, such as **Work**. Without one, it has the name that the service says. It is only a label: the same name can be there twice, and nothing depends on it.
4. The same sign-in can't be added twice.
5. Each account is renewed and disconnected alone. Nothing else changes.
6. **Each project says which accounts its agents may use.** More than one of the same app is fine: then an agent sees the tools of each, with the name of the account. Nothing is chosen for the user when there are several.
7. Lists that only the user sees, such as the issues, can show all accounts together. Each row knows its account, and everything that is sent goes out with that one. The user sees its name before.

Point 6 is for [connected apps](connected-apps.md). GitHub and GitLab give nothing to agents now.

## The pages

**Apps:** one row for each, with the number of accounts, or the name when there is only one. What needs the user is said here and beside **Apps** on the left: **Work: ends in 5 days**. An app without an account has **Connect**. Below are 70 apps that ADE has chosen, in categories, and a search finds others in the [registry](marketplace.md). **Add an app** connects one by its address or command.

**One app:** the accounts, who made it, its address, how the sign-in works, and where that is kept. Tools and rules are there when the app has some.

## How others do it

Looked at on 1 January 2027, by reading pages and not by using the program. [OpenBot](https://github.com/openbot-hub/openbot/blob/main/docs/architecture/integrations.md) shows GitHub in its marketplace as an app, but with one sign-in for each computer. Its tool servers can have more accounts: each is an entry of its own at the same address, with a name that the user can change, and a message names one with `@`. Agents never get the tokens there. ADE takes the names and the **Add account** button from it, and lets GitHub and GitLab have several too.
