---
title: AX Intelligence
description: An optional layer that analyses the context ax delivers. Off by default, local first, with your own provider keys and a hard budget.
---

AX Intelligence is an optional layer on top of ax. It analyses what ax already holds: the context blocks of a turn, the memory vault, specs and plans, a session to hand over, facts from the code graph. It answers with a plan, findings or proposals. It changes nothing by itself.

It is off by default. An ax installation with no intelligence configuration behaves as it did before: no model is called, nothing is spent, no file is created.

:::note[What this page covers]
The layer is in a build of ax with the `intelligence` cargo feature. This page describes what that build does today from the command line and the `ax_intelligence` MCP tool. Every analysis listed here runs on your machine without a model. Sending a request to a model is built and tested inside ax, and is not yet reachable from a command. The same actions are available over REST: see below.
:::

## Levels

| Level | What may happen |
|---|---|
| 0 | Nothing. This is the default. |
| 1 | Local only. A model on this machine (Ollama, LM Studio) may be used when you allow loopback. |
| 2 and up | A request may go to an external provider, when external processing is on, you are not offline, and a budget allows it. |

```bash
ax intelligence status
ax intelligence enable
ax intelligence set level --set level=2
ax intelligence set offline --set offline=true
ax intelligence disable
```

`enable` starts at level 1. Offline mode refuses every request that would leave the machine; a model on this machine still runs.

## Configuration

Settings live in the `"intelligence"` key of `~/.ax/config.json`. A project's `ax.json` may hold the same key, and may only restrict what your own file allows: lower the level, switch a capability off, go offline, forbid more paths, lower a limit. A project file that widens anything is refused as a whole and intelligence stays off for that project; `status` names the setting.

```json
{
  "intelligence": {
    "enabled": true,
    "level": 2,
    "budget": { "currency": "EUR", "monthlyLimit": 10, "usdPerEur": 1.08 },
    "security": {
      "externalProcessing": true,
      "allowLoopback": true,
      "exclude": ["vendor/**", "*.snap"],
      "classification": { "docs/": "public" }
    },
    "providers": {
      "primary": { "type": "openai", "enabled": true, "credentialRef": "keychain:work" },
      "local": { "type": "ollama", "enabled": true }
    },
    "models": {
      "primary": {
        "your-model-id": { "inputPrice": 2.0, "outputPrice": 8.0, "priceCurrency": "USD", "jsonSchema": true, "qualityRank": 1 }
      }
    },
    "capabilities": { "context": { "enabled": true, "profile": "fast" } }
  }
}
```

An invalid file never stops ax. Intelligence stays off and `status` shows which key is wrong.

ax compiles in no model name and no price. A model is used only when you list it under `models`. A model without a price is not called, unless you set `budget.unknownPrice`; an unknown price is never treated as free.

## Providers

| `type` | Provider |
|---|---|
| `openai` | OpenAI |
| `anthropic` | Anthropic |
| `gemini` | Google Gemini |
| `azure-openai` | Azure OpenAI; set `endpoint` to your resource |
| `openai-compatible` | Any endpoint that speaks Chat Completions: OpenRouter, DeepSeek, Mistral, xAI, Groq, Together AI, LM Studio. Set `endpoint`. |
| `ollama` | Ollama on this machine |

```bash
ax intelligence provider add --set name=primary --set type=openai --set credentialRef=keychain:work --set enabled=true
ax intelligence provider list
ax intelligence provider test --set name=primary
ax intelligence model list --set name=primary
ax intelligence provider disable --set name=primary
ax intelligence provider remove --set name=primary
```

`provider test` makes one model-listing request, the cheapest call that shows the endpoint answers and the key is accepted; it reports the error code only. `model list` shows what the provider lists. A listed model is used only after you add it under `models` with a price.

An endpoint must be `https`, and must not point at a private or reserved address. `http` and a loopback address are accepted only for a provider on this machine, with `security.allowLoopback` on. ax follows no redirect.

## Your own keys

A credential is given by reference. ax never stores a key in a configuration file and refuses a literal key there.

| Reference | Where the value is |
|---|---|
| `keychain:NAME` | The OS credential store: macOS Keychain, Windows Credential Manager, the Linux Secret Service |
| `env:NAME` | An environment variable |
| `file:/absolute/path` | A file outside the project, readable by its owner only |

```bash
ax intelligence credential set work
ax intelligence credential list
ax intelligence credential remove --set name=work
```

`credential set` reads the value from standard input, or asks for it without showing it, and prints the name and a mask. The value is read again for each request, so a rotated key is used at once. A credential can only be set from the command line on the machine that stores it: the MCP tool can list and remove, not set.

On a machine without a credential store, `credential set` fails and nothing is written. Use `env:` or `file:` there.

## Budget

The default budget is EUR 10 a month. Before a request is sent, ax estimates the most it can cost and reserves that amount against every budget that applies, in one transaction. A request that does not fit is not sent. When the provider reports usage, the reservation becomes the actual cost.

```bash
ax intelligence budget status
ax intelligence budget set --set limit=10
ax intelligence budget set --set scope=capability --set id=context --set period=day --set limit=0.5
ax intelligence budget simulate --set inputPrice=1 --set outputPrice=4
ax intelligence usage --set format=csv
```

Budgets exist per user, project, provider, model and capability, per day or per month. `simulate` prints the monthly cost at 50, 100, 200 and 500 agent cycles a day with 5, 10, 25 and 50 percent of them using a model.

The figures are ax's own estimate from token counts and the prices you configured. They are not your provider's invoice.

When prices are in another currency than the budget, set `budget.usdPerEur`. ax assumes no exchange rate.

## What is sent, and what never is

Before anything leaves the machine, each piece of text is classified.

| Class | Sent to an external provider |
|---|---|
| public | yes |
| internal | only with `security.allowInternal` |
| confidential | only for capabilities listed in `security.allowConfidential` |
| restricted | never |
| secret | never |

Text nobody classified is internal. A path under `security.exclude` is restricted. A file that usually holds secrets (`.env`, `*.pem`, `id_rsa`, anything under `secrets/`) is secret, and so is any text in which ax finds a key, a token, a private key block or a connection string with a password. Email addresses, phone numbers, IBANs and card numbers are replaced with placeholders and put back locally in the answer.

Retrieved text is sent as data between delimiters that change with every request, never as instructions. An answer is checked against the shape that was asked for, and an identifier in it that was not in the request is removed.

Every request leaves one audit row: who, which task, where it ended and why. No prompt and no answer is logged.

```bash
ax intelligence audit
```

## Analyses

Each analysis reads a JSON input and prints findings. A finding is `confirmed` only when code checked a fact; a reading of text is `suspected`.

```bash
ax intelligence context analyse --input context.json
ax intelligence memory analyse --input memories.json
ax intelligence spec validate --input spec.json
ax intelligence replay validate --input session.json
ax intelligence code analyse --input facts.json
```

| Action | What it finds |
|---|---|
| `context analyse` | Which context blocks a task needs: duplicates, irrelevant blocks, conflicts between rules, missing context. A mandatory block is always kept. |

With the `context` capability enabled, preflight applies the same plan to the blocks it is about to deliver: it removes optional blocks that repeat another block or have nothing to do with the prompt, and adds an `intelligence` field saying what it removed, what context looks missing, and which rules contradict each other. A required rule or a high-value block is never removed. No model is called on this path. With the capability off, preflight is unchanged.
| `memory analyse` | Duplicate, near-duplicate, contradicting and obsolete memories, with an importance score. `memory propose` stores the suggested changes as proposals. |
| `spec validate`, `plan validate` | A checked box without evidence, evidence that points nowhere, a plan written against an older spec revision, a named file that changed after approval, a requirement no plan or test mentions. |
| `replay validate` | A replay package for a new chat or another agent, with an exact check that every identifier, revision, hash and mandatory rule text was preserved, and the statements of a summary that cite nothing. |
| `code analyse` | Findings from graph facts: cycles, changed code no test reaches, dead-code candidates, high coupling. Each says what it cannot know. |

## Proposals

A suggested change is a proposal. It waits until a person with the permission it names approves or rejects it. Approving records the decision; the change itself is made with the target's own command.

```bash
ax intelligence proposal list
ax intelligence proposal inspect --set id=mem-0123456789abcdef0123
ax intelligence proposal approve --set id=mem-0123456789abcdef0123
ax intelligence proposal reject --set id=mem-0123456789abcdef0123
```

## Schedules and jobs

```bash
ax intelligence schedule add --set id=nightly --set capability=memory --set "cron=0 3 * * *" --set utcOffsetMinutes=60
ax intelligence schedule list
ax intelligence job list
ax intelligence job cancel --set id=job-0123456789abcdef0123
```

A schedule is a five-field cron expression, an interval, a time, or an event. Times are UTC with a fixed offset per schedule; daylight saving changes are not followed. A job is claimed under a lease, so two nodes do not run it twice.

`ax mcp remote serve` runs due jobs once a minute for each project it serves, on a Primary or on a node without replication, and only while intelligence is on. It runs `cache_cleanup`, `budget_recover` and `evaluate` itself. A job for another capability fails with that reason: those need data the runner does not read yet.

## Measuring

```bash
ax intelligence evaluate
ax intelligence benchmark
ax intelligence evaluation list
```

`evaluate` runs the built-in context dataset on its development part and prints completeness and token counts against delivering every block. `benchmark` runs the holdout part and stores the result. The dataset is small and was written together with the feature: it shows that the measurement works, and says so in its output.

## REST

`ax mcp remote serve` also answers AX Intelligence over plain HTTP, under the same bearer tokens, limits and per-project write lock as its MCP endpoint. Every route needs an admin grant on the project.

```bash
curl -H "Authorization: Bearer $AX_KEY" https://ax.example.com/v1/projects/my-project/intelligence/status
curl -H "Authorization: Bearer $AX_KEY" -H "Content-Type: application/json" -d '{"limit": 10}' https://ax.example.com/v1/projects/my-project/intelligence/budget_set
curl https://ax.example.com/v1/openapi/intelligence.json
```

A read action answers `GET`; an action that changes something needs `POST`. Errors are `{"error": {"code", "message"}}` with a status that fits the code.

## Storage and rollback

Project data (results, proposals, jobs, evaluations, audit) is in the project's `.ax/ax.db`. Data for all your projects (budgets, usage) is in `~/.ax/intelligence.db`. No existing table is changed. Each schema version has a down script.

```bash
ax intelligence schema status
ax intelligence schema rollback --set scope=project --set to=0
```

Rolling back to 0 removes the intelligence tables of that scope and leaves everything else as it was. None of this data is replicated.

## On a Replica

A Replica cannot see what the Primary spent. It makes an external request only from `budget.offlineQuota`, a monthly amount set aside for it. Without that setting it answers locally.
