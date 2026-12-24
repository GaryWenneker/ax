---
title: "Files"
description: "The indexed files as a tree, with language, size, symbols and parse problems."
---

Code > Files shows every file in the index as a tree. It needs `ax_files` with the admin grant.

![ax files in a terminal](/screenshots/cli-files.png)

## The tree

Filter by path or language; a file shows its symbols and lines. The counters show files, languages, symbols and problems. The last counter says when the index was last checked against the files on disk ("checked 2 min ago"). A sync that finds nothing to change still counts as a check, so a project nobody edited for days is not shown as days old. Hover it for the exact time, and for the time the newest file was indexed. It says "updated" when a change was written after the last check, and "indexed" for a server too old to report the check.

![The Files page](/screenshots/ax-admin-page-code-files.png)

## A file

Choose a file to see its language, size, the time it was indexed, its hash and its public symbols.

![A file open](/screenshots/ax-admin-page-code-files-file.png)

## On a phone

Files at phone width.

![Files at phone width](/screenshots/ax-admin-page-code-files-phone.png)

**Related:** [Indexing a project](/guides/indexing/) · [Stats](/admin/activity-stats/)
