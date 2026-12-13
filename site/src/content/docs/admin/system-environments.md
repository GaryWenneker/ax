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

**Initialize a project…** runs `ax init` in a folder. Choose what happens to skills, rules and policy: **Keep what is there** (the default for a folder that has `.ax`), Clean, Recommended, Full, **Only these** ids, or **Import a saved selection**, plus extra ids and a team policy location.

![Initialize a project](/screenshots/ax-admin-init-blade.png)

![A project initialized](/screenshots/ax-admin-init-done.png)

## Re-run on a project

On a project that has `.ax`, **Keep what is there** is chosen: the command gets `--profile existing` and nothing is switched on or off.

![A re-run keeps the skills, rules and policy that are there](/screenshots/ax-admin-init-keep.png)

## Quick start

With no environment yet, the page shows how to start one.

![The quick start](/screenshots/ax-admin-environments-quick-start.png)

## On a phone

Environments at phone width.

![Environments at phone width](/screenshots/ax-admin-page-system-environments-phone.png)

**Related:** [AX Admin](/guides/remote-admin/) · [Headless ax](/guides/headless-ax/)
