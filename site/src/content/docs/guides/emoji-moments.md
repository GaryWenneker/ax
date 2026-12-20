---
title: Emoji in agent answers
description: Agents connected to ax use an emoji only at fixed moments, at most one per answer. Choose Moments, Off or Free and pick the emoji per moment.
---

Agents in chats connected to ax (Claude Code, Cursor, Copilot, Codex and others) may use an emoji only at fixed moments. At most one per answer, at the start of one status line:

![The rule style from Cursor and from Copilot in the conflict view](/screenshots/ax-admin-shared-policy-conflict.png)

| Moment | Emoji |
|---|---|
| Task done | ✅ |
| Build or tests passed | 🟢 |
| Build or tests failed | 🔴 |
| Warning, risk or an irreversible step | ⚠️ |
| Waiting for your decision or password | ✋ |
| Restart or install | 🔄 |

Never in an explanation, in code, commits, pull requests, docs, or in the middle of a sentence.

![A chat with your own requests](/screenshots/ax-admin-detail-history-chat-gary.png)

## How agents get the rule

`ax_preflight` injects the rule `emoji-moments` into every chat, for every client, whether or not the rule file exists. It costs about 100 tokens the first time in a session; after that preflight only names it, like every other rule it already sent. `ax init --profile recommended` also writes it to `.agents/rules/emoji-moments.mdc` so the team can read or adapt it; seeding only creates the file when it is missing and never overwrites your edits. With an edited file in Moments mode, your text is injected instead. Switching the rule off (`ax rules disable emoji-moments`, or under **Settings → Skills & rules**) stops the injection.

![ax init --help](/screenshots/cli-help-init.png)

## The setting

`chat.emoji` decides what is injected:

![Emoji rule violations from ax_logs](/screenshots/cli-logs-emoji.png)

| Value | Effect |
|---|---|
| `moments` (default) | The rule above, with your emoji per moment |
| `off` | A rule that forbids every emoji |
| `free` | No emoji rule at all |

`chat.emojiMoments` maps a moment (`done`, `passed`, `failed`, `warning`, `waiting`, `restart`) to exactly one emoji. Both live in the project's `ax.json` under `chat`; `~/.ax/config.json` with the same keys applies to every project that sets none.

![A chat picked up again from its project](/screenshots/cli-session-resume.png)

```bash
ax settings set chat.emoji=off
ax tool ax_settings --args '{"action":"set","values":{"chat.emojiMoments":{"done":"🎉"}}}'
ax tool ax_settings --args '{"action":"set","values":{"chat.emojiMoments":null}}'
```

In ax-admin the same choice is under **Settings → Chat style**: the three modes and an editable list of moments and their emoji.

![Settings, Chat style: Moments, Off or Free and the emoji per moment](/screenshots/ax-admin-detail-chat-style.png)

## Monitoring

The turn hook (`Stop` in Claude Code, `stop` in Cursor, and the other clients' turn end) checks the final answer. It counts every emoji outside code blocks and inline code: a ZWJ sequence such as a family is one emoji, and ⚠️ with its variation selector is one too. Under Moments, one moment emoji at the start of a line is allowed; a second one, one in the middle of a sentence, or one that is not a moment is a violation. Under Off every emoji is a violation; under Free nothing is checked. The check takes microseconds; only an answer with a violation writes one row to the `rule_violation` table of `~/.ax/usage.db`.

![A table in a chat answer](/screenshots/ax-admin-detail-history-chat-table.png)

Per agent the emoji too many and turns, with the recent answers that broke the rule, come from `ax_logs`. Quoted text, the rule's own list of emoji and code are not counted:

![Preflight quality: the trend per agent and every preflight call of the period](/screenshots/ax-admin-preflight-quality.png)

```bash
ax tool ax_logs --args '{"quality": {"violations": "emoji"}}'
```
