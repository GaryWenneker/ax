---
title: "Environments"
description: "Every ax on this computer: start, stop, restart, switch."
---

System > Environments lists every ax on this computer, with folder, port, status, pid, version, uptime and health. It is always shown. See [Environments](/guides/remote-admin/#environments-every-ax-on-this-computer).

![ax mcp remote status](/screenshots/cli-remote-status.png)

## The list

Your environments, and other ax on this computer that announce themselves. Start, stop, restart and switch AX Admin to one.

![The Environments page](/screenshots/ax-admin-page-system-environments.png)

![An environment in your list, running](/screenshots/ax-admin-environments-page.png)

## Add an environment

**Add environment** opens a blade with the folder and port.

![Add an environment](/screenshots/ax-admin-environments-add.png)

## Before a change

A start, stop or restart asks first.

![A restart asks first](/screenshots/ax-admin-environments-confirm.png)

## An environment

An environment opens with its folder, address, configuration and the commands for a terminal.

![An environment open with its commands](/screenshots/ax-admin-page-system-environments-open.png)

![An environment in your list, open](/screenshots/ax-admin-environments-detail.png)

## Connect a local ax

A connection keeps the folder of its project, so **Start ax**, **Initialize** and **Add environment** fill it in. An ax on this computer that has no key in AX Admin yet shows **Connect**: AX Admin adds an admin key with that server's own `ax mcp remote key`, restarts the server once to load it, and connects.

![A local ax with Connect, its address and its folder](/screenshots/ax-admin-connect-local.png)

## Initialize a project

**Initialize a project…** runs `ax init` in a folder and installs only what ax needs to run. First comes the hard choice, **How agents use ax**: **MCP** (the ax MCP server, the default) or **CLI only** (the `ax` command with its instruction files and hooks, no MCP server). The IDEs on this computer are found and connected without a question; untick **Let ax choose** to pick them yourself.

![Initialize a project: MCP or CLI, no extras ticked](/screenshots/ax-admin-init-blade.png)

Everything else sits under **Extras (optional)** and is off until you tick it: **Rules and skills**, **Stack rules and skills**, the **Savings hook** and the **Claude Code status line**. Ticking **Rules and skills** opens the profiles: **Keep what is there** (the default for a folder that has `.ax`), Recommended, Full, **Only these** ids or **Import a saved selection**, plus extra ids and a team policy location. **What runs** shows the result as `--mode` and `--with`.

![Extras ticked: rules and skills open their profiles](/screenshots/ax-admin-init-extras.png)

Click the **Folder** field to choose the folder: AX Admin lists the folders of this computer, and you click through them as in a file dialog. Recent and known folders are one click away above the list, a project that already has `.ax` is marked **ax project**, a git repository **git**, and **Go to a path** opens a folder you type.

![Choose the project folder](/screenshots/ax-admin-init-folder-picker.png)

**Output** shows the run the way a terminal should: the command with its prompt, each step with a coloured mark, the next steps as a card with the commands in colour, and the result in green at the end. **Copy** takes the raw output.

![The output of ax init, step by step](/screenshots/ax-admin-init-output.png)

![A project initialized](/screenshots/ax-admin-init-done.png)

## Re-run on a project

On a project that has `.ax`, nothing is added: the command gets `--profile existing`, the rules, skills and stacks the project has stay, and its saved MCP or CLI choice is kept unless you change it.

![A re-run keeps the skills, rules and policy that are there](/screenshots/ax-admin-init-keep.png)

## After a new ax

When a newer ax is installed, a project keeps the rules, skills and agent files of the older one until `ax init` runs in it. AX Admin shows a bar on every page with the projects that still need it: **Run ax init** per project, or **Run for all**. They run one after another. In the list such a project has the badge **ax init needed** and its own **Run ax init** button. The project keeps its MCP or CLI choice, its rules and skills, its git hooks (or having none) and its serving configuration. **Later** hides the bar until the next page load.

![A project that needs ax init after a new ax was installed](/screenshots/ax-admin-init-due.png)

## Quick start

With no environment yet, the page shows how to start one.

![The quick start](/screenshots/ax-admin-environments-quick-start.png)

## On a phone

Environments at phone width.

![Environments at phone width](/screenshots/ax-admin-page-system-environments-phone.png)

**Related:** [AX Admin](/guides/remote-admin/) · [Headless ax](/guides/headless-ax/)
