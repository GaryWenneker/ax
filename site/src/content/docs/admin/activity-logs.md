---
title: "Call log"
description: "What was called and answered, secrets masked, with the tokens it cost and saved."
---

Activity > Call log (Pro mode) lists the MCP calls handled for this project. It needs `ax_logs` with the admin grant. See [MCP Logging & Quality](/guides/mcp-quality/).

![Call log in the light theme](/screenshots/ax-admin-page-activity-logs-light.png)

## The list

Time, tool, result, duration, tokens and characters sent, tokens saved and file reads avoided. Filter by tool, session or failures. Calls an ax part made itself carry the tag **internal** and count in no total.

![The Call log](/screenshots/ax-admin-page-activity-logs.png)

## A call

A call opens with what was sent and what ax answered, secrets masked. JSON is pretty-printed and coloured, XML and YAML coloured, Markdown formatted.

![A call open](/screenshots/ax-admin-detail-call-exchange.png)

![A JSON answer](/screenshots/ax-admin-detail-call-json.png)

## A preflight call

A preflight call shows its parts and "Context at this call".

![A preflight call](/screenshots/ax-admin-detail-call-preflight.png)

## Raw data

In Hardcore mode **Raw data** shows the whole record as a tree.

![The raw data of a call](/screenshots/ax-admin-detail-call-raw.png)

## Long logs

The list is virtual: it stays fast with any number of calls.

![A long call log](/screenshots/ax-admin-detail-virtual-call-log.png)

## On a phone

The Call log at phone width.

![The Call log at phone width](/screenshots/ax-admin-page-activity-logs-phone.png)

**Related:** [MCP Logging & Quality](/guides/mcp-quality/) · [Preflight quality](/admin/activity-preflight/)
