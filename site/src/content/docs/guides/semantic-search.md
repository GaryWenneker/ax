---
title: Semantic search
description: Find memories by meaning, also across languages, with a small local embedding model that ax downloads and checks for you.
---

Recall matches the words of a question by default. With semantic search on, `ax recall`, `ax_recall`, `ax neural search` and `ax_neural_search` also rank memories by meaning. A Dutch question then finds an English memory: "wanneer onderzochten we database vergrendeling" finds the memory about SQLite lock contention.

![ax recall finds nothing for a Dutch question until the model is on; then it finds the English memory about the SQLite lock](/screenshots/cli-semantic-recall.png)

The model runs inside ax. There is no extra program, library or service, and no text leaves the machine.

Semantic search is in the headless ax for macOS, Linux and Windows on x64. The Windows on Arm build does not have it yet: there `ax model` says that search stays lexical.

A recall within a period, a session or a kind uses meaning too: `ax recall "database vergrendeling" --since "vorige week"` finds the lock memory of last week and leaves out older ones. The History page in AX Admin searches its period the same way.

## Turn it on

In AX Admin, open **Settings → Semantic search** and press **Download and turn on**. The card shows whether GitHub can be reached first, then the download progress. The Vault shows a link to this section while semantic search is off.

![AX Admin, Settings, Semantic search: the two models, whether GitHub and Hugging Face can be reached, the Download and turn on button and the folder field](/screenshots/ax-admin-detail-semantic-search.png)

From a terminal:

```bash
ax model list
ax model check
ax model pull multilingual-e5-small --use
```

![ax model list shows the two models; ax model check says whether GitHub and Hugging Face can be reached](/screenshots/cli-model-list.png)

`ax model use <id>` turns an installed model on, `ax model off` turns semantic search off, `ax model remove <id>` deletes a model and `ax model status` says what is on. Every command takes `--json`. Agents use the MCP tool `ax_neural_model` with the same actions.

## The models

| Model | Size | Languages | License |
|---|---|---|---|
| `multilingual-e5-small` (recommended) | 135 MB | About 100, Dutch and English among them | MIT |
| `paraphrase-multilingual-minilm-l12-v2` | 128 MB | About 50, Dutch and English among them | Apache-2.0 |

Both are int8 ONNX models with 384 dimensions.

## Where the model comes from

ax downloads the files from the `models-1` release of the ax repository on GitHub. When GitHub cannot be reached it falls back to the same files on Hugging Face, pinned to a fixed revision. Each file is checked against the SHA-256 that is built into ax before it is used, so a changed or broken file is refused. Downloads use the proxy settings of the environment and the system, the same as other ax downloads.

A managed Windows laptop works: ax needs no admin rights, installs nothing outside `~/.ax/models`, and only needs to reach github.com (and the GitHub download host it redirects to). Run `ax model check` to see whether that works from your network.

## Load from a folder

When downloads are blocked, copy the files from another computer and load them from a folder:

```bash
ax model pull multilingual-e5-small --from D:\ax-models --use
```

The folder may hold the release names (`multilingual-e5-small-int8.onnx`, `multilingual-e5-small-tokenizer.json`) or the Hugging Face names (`onnx/model_qint8_avx512_vnni.onnx`, `onnx/tokenizer.json`). ax checks the same SHA-256. AX Admin has a folder field for this in the same card.

## How it works

The model lives in `~/.ax/models/<id>/` with a `manifest.json`. Memory vectors are stored in the project database, in `neural_embedding`, per memory and model. A memory gets its vector on the next search, a few dozen per search, and again when its text changes. Recall fuses the word ranking and the meaning ranking; with no model on, recall works as before.
