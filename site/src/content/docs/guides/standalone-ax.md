---
title: Standalone server and replicas
description: Run Ax as a long-lived primary or replica, with authenticated UDP change notifications and resilient HTTPS synchronization.
banner:
  content: |
    The Command Center is being phased out. <a href="/guides/phase-out/">ax-admin is the visual interface</a>.
---

Ax can run independently of an IDE. A **primary** maintains an enrolled Ax project; one or more **replicas** contribute their existing knowledge and receive the combined cluster state. Native records remain intact, and received policy stays in review. The optional LAN notification channel makes synchronization responsive, while HTTPS polling catches missed notifications.

![An existing project: refused until Re-run on an existing project is ticked](/screenshots/ax-admin-init-rerun.png)

> **Availability:** `ax server` is part of headless ax and of the full ax. On a headless server, set a node up from [`ax-admin`](/guides/remote-admin/#this-node) or with the commands below; the Settings pages named on this page belong to the Command Center of the full ax. Standalone server mode is available in the current `main` source. [Build the CLI from main](/getting-started/installation/#build-ax-yourself) until downloadable releases include it. CLI `sync` stages a mirror; Settings pairing and CLI `apply` apply the received graph, indexed source, logs, conversation history and memories. Policies require separate review.

## Choose your setup

| Setup | Primary | Replica | Notification |
|---|---|---|---|
| All on one computer | Runs locally | Separate project directory | UDP on loopback, HTTPS/HTTP pull |
| Computers on the same LAN | One machine or Docker host | Another trusted machine | Signed UDP + authenticated HTTPS |
| Remote/cloud or separate networks | HTTPS reverse proxy | External desktop/server | HTTPS polling; UDP is optional and LAN-only |
| Existing ChatGPT / IDE client | Existing [Remote MCP](/guides/remote-mcp/) endpoint | Not required | OAuth MCP is separate from node replication |

This guide covers **node replication**, not sharing an individual memory or exporting a policy pack. An authorized replica receives the enrolled project's graph, indexed source, logs, working context, durable conversations and memory/policy records, including inactive and not-shared items. **Only join machines that you trust with the full project state.** Export and sharing flags remain unchanged and still govern their separate workflows.

![Settings > Policy sharing](/screenshots/ax-admin-page-system-settings-section-policy-sharing.png)

## Complete project synchronization

Protocol 3 transfers memories, rules and skills together with the complete graph: nodes, relationships, unresolved references, communities, metadata and stored source contents. It also transfers project agent metrics, daily MCP log files, structured MCP/agent usage records, working context, cached context, durable transcripts, documents, tasks and hooks. Global machine accounts, credentials and unrelated projects remain local.

![The call log with the calls the agent hooks recorded](/screenshots/ax-admin-hooks-call-log.png)

Each node contributes its native records. Received graph IDs and source paths use `ax-replica/<node>/`, so colliding IDs and filenames remain distinct and graph/source queries work without copying the other machine's working tree. Local re-indexing preserves received namespaces. Memory projection rebuilds its full-text and vector indexes. Received rules and skills still require review before activation.

![A re-run keeps the skills, rules and policy that are there](/screenshots/ax-admin-init-keep.png)

Graph/history databases and log files use verified 512 KiB content-addressed chunks. This allows indexes larger than the existing 8 MiB knowledge envelope. The Primary validates assembled databases, schemas, relationships and counts before accepting a contribution. Knowledge revisions and dataset heads are retained separately, so log/index changes do not repeatedly archive unchanged knowledge. Transfers reuse chunks. Received log history survives source rotation, truncation and removal. Accepted conversation history is retained when a native cache/context cleanup omits older rows, so later replicas can still retrieve it. Logging history and live trace label remote lines by node.

![Commit lines with pull request links](/screenshots/ax-admin-detail-history-commit-links.png)

Settings shows per-origin counts, last completed synchronization and actual service state: green running, orange waiting/review, red error and gray stopped/unconfigured. A complete sync is reported only after graph/history and memory/policy application finish. Graph replacement affects only that origin; missing knowledge never deletes an accepted memory, and local edits remain protected.

![A colleague's new agent marked New since your last visit](/screenshots/ax-admin-shared-policy-new.png)

Both nodes need protocol 3; update and rebuild older installations together. The knowledge envelope remains bounded to 8 MiB and 10,000 records per kind; dataset manifests allow at most 64 origins, 3,660 log files per origin and 8 GiB of graph/history/log data. Conversation history is bounded to one million rows per origin. Capacity failures are explicit and cannot report a completed sync. Unreferenced chunks are reclaimed after a 24-hour grace period; current dataset heads remain pinned.

![ax-admin — sync and rebuild index on a connected environment](/screenshots/ax-admin-operations.png)

## 1. Use an existing project or initialize a new one

Keep an existing initialized Ax project, including its `.ax/ax.db`. For a new project only, run this on the primary and separately on the replica, replacing the directories with your own:

![The Rules page with Shared with you closed to one line above the project's own rules](/screenshots/ax-admin-shared-routes-closed.png)

```sh
ax init /absolute/path/to/project
```

You do not need to share a working tree or copy `.ax/ax.db` from one machine to another. The two registered project directories must exist and be independently initialized.

![A project initialized](/screenshots/ax-admin-init-done.png)

## 2. Create the primary configuration

On the primary:

![ax mcp remote init without flags writes .ax/remote-mcp.json and prints the key once and the serve command](/screenshots/cli-remote-init-defaults.png)

```sh
ax server init \
  --config ./ax-primary.json \
  --role primary \
  --cluster studio \
  --project knowledge \
  --path /absolute/path/to/project
```

The command generates a stable node ID and refuses to overwrite an existing file. The configuration contains only the **name** of the authentication-token environment variable. Create one secret with at least 32 random, non-whitespace ASCII characters:

![ax mcp remote serve in a folder without a configuration names the places it looked and suggests ax mcp remote init](/screenshots/cli-remote-serve-no-config.png)

```sh
export AX_SERVER_KNOWLEDGE_TOKEN="$(openssl rand -hex 32)"
```

Store this secret securely. Provide the same token to the trusted replica through its environment or a secrets manager. Never commit the token to Git or place it inside the configuration JSON.

![A project rule and a team repository's rule with the same id; the project's is in effect](/screenshots/ax-admin-shared-routes-conflict.png)

This token is a **pairing key**: the Primary accepts it only on its enrollment route. A Replica does not require manual approval on the Primary. When it pairs with valid `primary_url`, cluster/project IDs and pairing key, the Primary registers it and answers with a credential that belongs to that node alone (`axn_…`). The Replica stores that credential and sends it, never the pairing key, on every snapshot, exchange, chunk and UDP request. The Primary records the Replica in Settings so operators can see its endpoint, last-seen/sync state and revoke or block it later.

![Settings, Neural Intelligence: each part with its own switch and the key it sets](/screenshots/ax-admin-settings-neural.png)

To run on a single computer:

![A workflow run on the canvas](/screenshots/ax-admin-page-agent-workflows-open.png)

```sh
ax server run --config ./ax-primary.json --bind 127.0.0.1:9070
```

For a LAN or Docker-hosted primary, use a private network and put HTTPS in front of the Ax HTTP port:

![ax isn't running · Start ax, with the folder and port of the environment](/screenshots/ax-admin-start-ax.png)

```sh
ax server run \
  --config ./ax-primary.json \
  --bind 0.0.0.0:9070 \
  --allow-private-http \
  --push-port 9072
```

`--allow-private-http` accepts a private or link-local interface address (for example `--bind 192.168.1.20:9070`) or a wildcard. A wildcard is accepted only when every interface it listens on has a private address: `0.0.0.0` checks the IPv4 addresses, `::` checks all of them. Inside a Docker container that is the case. On a host with a public address the server refuses to start and names that address; bind the private interface address instead.

![A folder that was never initialized: Not initialized, with Initialize instead of Start](/screenshots/ax-admin-init-not-initialized.png)

With `--managed`, the control routes used by the Command Center answer on `127.0.0.1` with the same port. For a specific interface address Ax opens a second listener on `127.0.0.1`; for a wildcard bind the main listener serves them and answers only connections from this machine.

![Settings > Command Center sign-ins](/screenshots/ax-admin-page-system-settings-section-command-center-sign-ins.png)

**Do not expose plain HTTP or the Ax Command Center to the public Internet.** Put a properly configured HTTPS reverse proxy in front of the authenticated HTTP endpoint.

![ax mcp remote proxy --help: the bridge for an IDE that speaks only stdio](/screenshots/cli-help-mcp-remote-proxy.png)

## 3. Join a replica

On a second trusted machine, use the **same cluster and project IDs**:

![Adopting a global rule whose id the project already has asks first](/screenshots/ax-admin-shared-routes-replace.png)

```sh
ax server init \
  --config ./ax-replica.json \
  --role replica \
  --cluster studio \
  --project knowledge \
  --path /absolute/path/to/replica-project \
  --primary https://primary.example.com
```

The URL must resolve to the authenticated Ax Primary and be an **origin** without a path, query or user credentials. Use HTTPS for remote access. Explicit private or loopback IP addresses also support HTTP, for example `http://192.168.1.20:9070` on a trusted LAN or `http://127.0.0.1:9070` on the same computer.

![ax mcp remote login --help: the same sign-in from a terminal](/screenshots/cli-help-mcp-remote-login.png)

Set the same `AX_SERVER_KNOWLEDGE_TOKEN` as on the primary and pair the replica once:

![A team server's agent in its blade, with Adopt into this project](/screenshots/ax-admin-shared-routes-item.png)

```sh
ax server enroll --config ./ax-replica.json
```

Pairing stores this node's own credential in `~/.ax/server/node-credentials/` (readable only by your user, mode 0600). Synchronization uses that credential; the pairing key is not sent again. Then make an initial authenticated exchange (local knowledge is contributed first, then the combined snapshot is staged):

![ax mcp remote init --help: the configuration and the first API key](/screenshots/cli-help-mcp-remote-init.png)

```sh
ax server sync --config ./ax-replica.json
ax server status --config ./ax-replica.json

# Apply verified graph, source, logs, history and memory to this project
# using separate identities for each contributing node:
ax server apply --config ./ax-replica.json
```

Then start the replica's long-running service:

![The quick start](/screenshots/ax-admin-environments-quick-start.png)

```sh
ax server run \
  --config ./ax-replica.json \
  --bind 127.0.0.1:9073 \
  --push-port 9072 \
  --sync-interval-seconds 60 \
  --auto-apply-memories
```

The replica uses its own transient UDP socket, so it can run on the same host as the primary. The 60-second timer is a **fallback**, not the normal expected LAN-update latency. **With `--auto-apply-memories`**, verified graph, cached source, logs, conversations and memory are applied to the replica's project. Received memories can be recalled and keep their enabled flags. Without it, received data remains staged until you run `ax server apply`. Policy rules and skills remain staged for review; never activate new executable instructions automatically.

![ax server apply --help](/screenshots/cli-help-server-apply.png)

## 4. How near-realtime updates work

1. The replica sends an authenticated registration over UDP to the configured primary every 10 seconds. It reads its node credential again before each one, so a replica that pairs (or pairs again) while `ax server run` is running starts or resumes UDP updates within one heartbeat, without a restart. Until it has a credential it sends nothing and relies on HTTPS polling.
2. The primary tracks connected project/node IDs and their real UDP source addresses. Missing heartbeats expire after 45 seconds.
3. Every three seconds the primary checks each project that has a registered replica. It builds a snapshot and compares its revision only when the project database, its WAL, the MCP logs or the usage database changed since the last check.
4. On a new revision, it sends a **signed UDP change notification** to registered replicas.
5. The replica verifies the message, contributes its native project data, and receives the combined knowledge and chunked datasets using the project-specific secret over HTTP(S).
6. If UDP is dropped or blocked, a scheduled HTTPS pull still converges the mirror.

UDP sends **only change metadata**, not memories, rules, skills or project files. It does not replace HTTPS authentication and does not elect a new primary.

![A rule opened, with the rules and skills it names](/screenshots/ax-admin-shared-policy-item.png)



## What you will see in Ax

The replicas keep their own Command Center. After complete application, received graph and cached source are available to graph queries and file previews, conversations remain in the project history, and imported notes are available in the Memory Vault with independent namespaced IDs. The screenshot below shows the **actual Ax Memory Vault interface**, not simulated replica network activity.

![Ax Command Center Memory Vault interface](/screenshots/cc-memory-vault-dark.png)

Policy changes received by a replica are staged separately and are **not active by default**. Use the existing Policy Review workflow when you decide to import and approve them. The image below is an actual capture of Ax's review UI, not a claim that a live LAN synchronization was captured.

![Ax Command Center policy review interface](/screenshots/cc-policy-review-dark.png)

## 5. Check status and recover from outages

```sh
ax server status --config ./ax-replica.json
ax server sync --config ./ax-replica.json
```

The status output reports the last attempt, last successful revision and failures for every enrolled project. If the primary goes offline, the replica keeps its last verified staged mirror. Once network connectivity returns, the next signed notification or HTTPS polling cycle can update it.

![ax offline status](/screenshots/cli-run-offline-status.png)

A successful **mirror** does not overwrite the replica's local database. When you enable complete application, received graph/source and conversation history are projected separately from native records. Memories use stable, namespaced IDs and a ledger recording the last applied version. If a user modifies an imported memory locally, subsequent syncs detect the conflict instead of replacing it. Missing remote records never delete local records, including unchanged imports. Every record a node sent is retained on the Primary; collisions from different nodes keep separate IDs. Policies are not activated automatically. The selected revision of the mirror remains under `.ax/server/replicas/` for review; older revisions are removed once a newer one is selected.

![One conflict selected, with the actions for several at once](/screenshots/ax-admin-conflict-bulk.png)

## Empty Primary, existing Replica and conflicts

Pairing an Ax environment that contains months of work to an empty Primary does not reset that environment. Its native memories, rules and skills are contributed through authenticated project-scoped exchange. The Primary retains the contribution and makes the combined knowledge available to other replicas. Original IDs and records in the contributor's database are unchanged.

![Settings > Skills and rules in AX Admin](/screenshots/ax-admin-page-system-settings-section-skills-rules.png)

Different nodes that use the same record ID retain separate copies. A locally edited imported memory is preserved and contributed as a local variant; an unchanged imported copy is not uploaded again. Received rules and skills remain pending until you approve them. An unchanged approved import is also excluded from uploads, preventing feedback loops.

![Extras ticked: rules and skills open their profiles](/screenshots/ax-admin-init-extras.png)

Missing knowledge records never delete accepted memories, rules or skills. Knowledge contributions remain in `ax_node_contributions`: per node the latest revision, plus one compacted revision that holds the last value of every record from older revisions; the current graph/source dataset for an origin replaces only that origin's imported graph. Accepted conversation rows and log contents are retained even after native cleanup or log truncation, including for newly joined replicas. The replica keeps the selected staged revision under `.ax/server/replicas/` and removes older ones. Source contents and graph records are included through verified, whitelisted database exports. Provider keys, client tokens and unrelated project data remain local.

![Preflight quality: the trend per agent and every preflight call of the period](/screenshots/ax-admin-preflight-quality.png)

Update **both Primary and Replica** to the current build. A Primary without the preserve-and-exchange endpoint is rejected; the client keeps its local data. Enrollment credentials now authorize contributing the enrolled project's full knowledge, including private records, so choose a Primary you trust with that data.

![Choose the project folder](/screenshots/ax-admin-init-folder-picker.png)

The knowledge envelope retains its 8 MiB and 10,000-record-per-kind limits; its contribution archive is capped at 64 MiB. Older revisions of a node are compacted on each exchange, so the archive stays near twice the node's knowledge size instead of growing with every change. Graph, source, history and logs use separate 512 KiB chunks, with an 8 GiB total dataset limit, up to 64 origins and 3,660 log files per origin. History exports and retained heads allow up to one million rows. Reaching a limit rejects the new contribution with an error; it never drops an accepted record to make room. Compaction only removes values that a later revision of the same record from the same node replaced. Keep normal backups of your project state. Release and deployment remain paused.

![A session opened from the call log](/screenshots/ax-admin-page-activity-logs-open.png)

## 6. LAN discovery versus registration

`ax server discover --config ./ax-replica.json --seconds 5` lists candidate peers when a primary was started with `--discovery-port 9071 --advertise https://primary.example.com`. Announcements are public hints, never authentication. The replica continues to trust only its configured `primary_url`.

![ax server discover --help](/screenshots/cli-help-server-discover.png)

**UDP registration is different**: it uses `--push-port 9072` and messages signed with a key derived from the replica's own node credential, so only a paired node can register and receive change hints. The primary stores that push key in its access database (`global.db`) when it issues the credential. It is derived separately from the stored credential verifier, but anyone who can read the access database, such as a copied backup, can still sign UDP registrations and change hints for paired nodes, so protect that file and its backups like the credentials themselves. Such a forger can only move where hints go or announce revisions; data still needs the node's real `axn_` credential over HTTPS. Credentials issued before this key was stored have no push key: those replicas rely on HTTPS polling until they pair again. Registration never automatically trusts a new node simply because it answered an announcement. The primary listens for UDP on the same address as `--bind`: with the default loopback bind only replicas on the same computer can register, so bind a private interface (with `--allow-private-http`) for LAN replicas. Each signed message carries a one-time nonce, and a captured message sent again is ignored. The primary checks a message's shape, cluster and timestamp first, then looks the node up in a snapshot of all paired nodes' keys that it reads from its access database at most once every 5 seconds. A message for a node ID outside that snapshot is dropped without a database query, so a flood of datagrams, even one that makes up a new node ID per packet, costs at most one access-database read per 5 seconds and cannot push a paired node out of the snapshot. Heartbeats signed with a revoked credential stop being accepted within those 5 seconds, and a newly paired node is accepted from the next snapshot, within the same 5 seconds.

![Settings > Sign-ins: who signed in to the environment](/screenshots/ax-admin-page-system-settings-section-sign-ins.png)

## 7. Docker, hosting and remote clients

For Docker, mount project data and the server JSON as persistent read-only inputs where appropriate, pass token environment variables through secret injection, and expose UDP 9072 only on trusted networks. On cloud platforms where UDP is unavailable, set `--push-port 0`; HTTPS polling continues automatically.

![ax mcp remote serve --help: the server a cloud deploy runs](/screenshots/cli-help-mcp-remote-serve.png)

For browser login and AI clients such as ChatGPT, use the existing [Remote MCP and browser login](/guides/remote-mcp/) instructions. OAuth client connections, policy sharing, and standalone node replication are three **separate** concerns.

![Add connection with Browser sign-in: client ID, write and admin access](/screenshots/ax-admin-detail-browser-sign-in-form.png)

## 8. Run the primary in Docker Compose

A production-oriented starting point is available at [deploy/standalone/compose.yaml](https://github.com/GaryWenneker/ax/blob/main/deploy/standalone/compose.yaml). The image is built from the Rust workspace and contains the bundled Command Center, but it runs only the standalone authenticated server by default.

![Sources: a team policy repository, a synced folder and a shared ax server](/screenshots/ax-admin-shared-routes-sources.png)

1. Create `deploy/standalone/primary-project`, make the directory writable by Linux UID/GID **10001**, and initialize it with `ax init` (from the host if Ax is installed, or by using the container: `docker compose run --rm primary init /data/project`). It needs a writable `.ax` directory.
2. Create a `primary.json` configuration using `ax server init`. When storing it for the container, set the registered project `path` to **`/data/project`**, not the host's absolute path. Do not change the stable generated node ID or the token environment-variable name.
3. Provide `AX_SERVER_KNOWLEDGE_TOKEN` through a **private**, untracked environment file or secrets manager. The primary and trusted replicas use the same value for this particular project.
4. Start the service:

```sh
cd deploy/standalone
docker compose build
docker compose up -d
docker compose ps
docker compose logs -f primary
curl -fsS http://127.0.0.1:9070/health
curl -fsS http://127.0.0.1:9070/openapi.json   # the server's public routes as an OpenAPI 3.1 document
```

`/openapi.json` needs no credential and names routes and their answers only, never a project, node or key. A project route asks for the node credential first: without one the answer is `401`, also for a project id the server does not hold, so project ids cannot be probed.

![The Agents page with an agent from the repository, from a shared global location and from a shared ax server](/screenshots/ax-admin-shared-routes-agents.png)

The image compiles the whole Rust workspace, so the build needs room. Give Docker or the Podman machine at least **8 GB of memory and 60 GB of free disk**. With 4 GB the compiler is killed for lack of memory: limit the parallel jobs with `docker compose build --build-arg CARGO_BUILD_JOBS=2`, the same `--build-arg` works with `podman build`. On Podman, `--layers=false` keeps the large build stage from being stored as a layer when disk is tight.

![The Add a limit modal](/screenshots/ax-admin-page-agent-budgets-new.png)

The default Compose port binding is **host-loopback only**. Access from other machines requires a trusted HTTPS reverse proxy; do not expose the plaintext Ax listener directly. If the replicas are on a private LAN, explicitly enable the commented **UDP 9072** host port and start Ax with `--push-port 9072`. If they are on different networks or your host firewall blocks UDP, keep `--push-port 0`: periodic authenticated HTTPS polling is still supported.

![Keep one file, trash the other](/screenshots/ax-admin-conflict-files.png)

For backups, stop the service and back up the complete `primary-project/.ax` state and separately back up the server configuration. Keep credentials in your secret store, never in the backup of a public repository. Upgrades: rebuild the image from a tested main release, run `docker compose up -d --build`, and verify the health endpoint.

![ax server status](/screenshots/cli-run-server-status.png)

## Pair a replica again

Replicas paired before per-node credentials existed sent the shared project key on every request. The Primary now accepts that key only for enrollment, so such a replica stops synchronizing and reports that it has no replication credential. There is no transition period. Pair each existing replica once:

![Add connection: the address and the credentials, checked before anything is saved](/screenshots/ax-admin-detail-add-connection.png)

- **CLI replica:** with the project's `token_env` variable set, run `ax server enroll --config ./ax-replica.json`. A running `ax server run` picks up the new credential on its next sync and heartbeat; no restart is needed.
- **Command Center replica:** open **Settings → Replication**, choose **Remove local configuration**, and connect to the Primary again with the same shared key.

Pair again the same way when the replica lost its credential file. If the Primary still holds a live credential for that node ID, enrollment answers 409: block the node on the Primary, choose **Allow re-enrollment**, and pair again.

![ax-admin Usage: plan limits according to Claude, the same week in ax's tokens, and the top threads](/screenshots/ax-admin-detail-usage-limits.png)

Blocking a node revokes its credential at once. The shared key still pairs **new** node IDs, so when you block a node because its operator should lose access, also give the project a new pairing key and pair the remaining replicas with it.

![The New skill modal](/screenshots/ax-admin-page-shared-skills-new.png)

## Troubleshooting

- **401 Unauthorized, or "This node has no replication credential":** the replica has not paired, or the Primary no longer accepts its credential (the node was revoked, or the Primary's database was reset). Pair it again, see [Pair a replica again](#pair-a-replica-again).
- **"The stored node credential ... is invalid" or "is not a regular file":** the credential file under `~/.ax/server/node-credentials/` is damaged. Pair again; pairing discards the damaged file and stores a new credential. If the Primary still holds a live credential for this node ID it answers 409, see the next item.
- **Command Center setup failed after pairing:** when a Replica setup pairs and a later step fails (settings, Primary connection or start), what happens to the credential depends on the node. For a first setup (no saved settings yet) the Command Center removes the credential that attempt stored, and the next attempt pairs as a new node; the Primary still lists the node from the failed attempt, so block it there if you want the list clean. When saved settings already exist (reconnecting a managed replica, or pointing it at another Primary), the node keeps its node ID and the credential the attempt received, so the next attempt presents it and pairs again without an "already paired" error. A credential the node already held before the attempt is always kept.
- **Enrollment returns 403:** the pairing key does not match a project on the Primary, or the node or its project access was blocked.
- **Enrollment returns 409 ("already paired"):** another credential is live for this node ID. On the Primary, block the node and choose **Allow re-enrollment**, then pair again.
- **Replica cannot contact the primary:** check the configured HTTPS origin, TLS termination and TCP port; no automatic discovery-based promotion occurs.
- **No immediate LAN update:** verify UDP 9072 is allowed through both firewalls and the primary is still running. Manual sync and periodic polling remain available.
- **Status shows mirrored, not applied:** default behavior stages snapshots without database modifications. Run `ax server apply --config ...` once or enable `--auto-apply-memories` for continuous graph/source, log, history and memory application. Policy still needs review.
- **Memory projection reports conflicts:** an imported memory was edited locally or its ledger does not match. The local value is preserved; investigate the conflict before reapplying.
- **"snapshot exceeds size limit":** one replication snapshot holds at most 8 MiB of memories, rules and skills together, and at most 10,000 records of each kind. The error names each kind with its size. Remove or shorten records of the largest kind; the project synchronizes again on the next attempt. The check runs before any dataset is exported, so a failed attempt does no other work.
- **Different projects seem to cross over:** stop using the service and check project IDs, cluster IDs and tokens. Each project must have its own independent secret.

See the implementation [in the public repository](https://github.com/GaryWenneker/ax/tree/feature/standalone-ax). This is a development branch, not an announcement that CI, releases or production deployment have passed.

![Plan limits from Claude and GitHub Copilot](/screenshots/ax-admin-detail-usage-plan-limits.png)


## Team members, clients and tokens

Open **Settings → Team** in the local Command Center, then choose **Add member**. Enter a name, an optional email address, and a role. An existing standalone installation gets an initial local Owner automatically; its project data and current local access remain available. Change a member's role with the role selector or use Disable/Enable. The last active Owner's controls are locked; only an Owner can assign or change ownership. Disabling a member requires confirmation because their clients lose access, and a lower role takes effect on the next authenticated request. The role guide below the member list explains each role.

![Local MCP controls with consistent spacing and dropdown chevron](/screenshots/cc-settings-remote-dark.png)

Open **Settings → Clients & tokens** and choose **Add client**. Enter the application name, select its type and an active team member, then issue a token. Use **Copy token** before dismissing the one-time notice: Ax stores a verifier, never its plaintext, and cannot show it again. Switching to another settings section clears that notice. Tokens use the `axc_` namespace.

![Settings > Clients & tokens](/screenshots/ax-admin-page-system-settings-section-clients-tokens.png)

Use the labeled permission checkboxes and **Save scopes** to choose permissions. Scopes unavailable to the member's role are disabled; a Read-only member cannot receive write or administration permissions. **Discard changes** restores the saved permissions. A failed save keeps your draft so you can correct or retry it. Each client lists token prefixes, creation time and last use. **Revoke token** disables a single credential; **Revoke client** disables that client's credentials without affecting the member's other clients. **Rotate tokens** issues a replacement and immediately invalidates all older credentials for that client. Confirm these actions and keep the replacement before closing its one-time notice.

![Tokens over time, saved tokens split by tool](/screenshots/ax-admin-detail-usage-chart-split.png)

The selected settings section survives a reload and can be bookmarked: `/settings?section=team`, `/settings?section=clients`, or `/settings?section=nodes`. Filter settings by **Access** to show all three entries. Each access section refreshes while open; **Refresh** reloads its current data. Read-only sessions display the records with mutation controls disabled.

![Users & roles: what a connection may do is decided by the server](/screenshots/ax-admin-page-system-settings-section-users-roles.png)

Client credentials can call explicitly scoped HTTP APIs using `Authorization: Bearer <token>`. Management endpoints require `admin:team`, `admin:clients` or `admin:nodes`. A client credential cannot invoke the terminal, run arbitrary Command Center actions or act as a replica. Local browser management requires the local owner session and a CSRF token; shared read-only Command Center cannot change access records.

![Sessions with their calls, next to the Vault and the Call log](/screenshots/ax-admin-hooks-sessions.png)

For [Remote MCP](/guides/remote-mcp/), add the member's stable ID to the desired project's `subjects` in the remote config and to `write_subjects` when writes are allowed. Both the project's explicit grant and the client's effective tool scope are required. Revoked tokens and role/scope changes are checked on every request, including existing MCP sessions. OAuth and configured API-key access remain supported.

![Team roles and member status in Dark](/screenshots/cc-access-team-dark.png)

![Clients, effective scopes and credential metadata](/screenshots/cc-access-clients-dark.png)

## Configure nodes from Settings

Open **Settings → Replication → Set up replication** in the local Owner Command Center. Setup opens in a centered modal. With a saved configuration, the overview displays actual service and sync state.

![Settings > Local models](/screenshots/ax-admin-page-system-settings-section-local-models.png)

1. Choose **Primary** on the hosting computer. Select the private interface IP other machines can reach. IDs, a local port and a shared credential are generated automatically. Advanced options provide overrides or a public HTTPS proxy origin.
2. Copy the shared credential and advertised Primary URL from the overview. The credential is masked with eye/copy controls and kept in the OS credential store.
3. On another computer, choose **Replica** in the setup modal. Select a discovered Primary or enter its URL, then enter the shared credential. Authenticated enrollment returns cluster/project IDs and the node's own credential, which the managed node stores under `~/.ax/server/node-credentials/` and uses for every replication request. An advanced project override is needed only for a Primary serving multiple projects. The Primary port is already in its URL; the Replica's local port is allocated automatically.
4. Choose **Connect to Primary**. Ax exchanges and validates the full project datasets before saving settings. Local records remain protected and received policy requires review. The overview shows real service state, active replicas, dataset counts and completed sync time. Activity respects reduced-motion preferences.
5. **Stop managed node** stops replication and disables automatic startup until restarted. **Remove local configuration** stops it, removes settings and its credential, and removes the stale local-node card. Synchronized project data is retained. Both actions require confirmation.

Configured services start automatically when `ax web`, stdio MCP or Remote MCP starts, including IDE refresh and daemon mode. They reuse the saved node identity and credential and survive the parent process closing. Ax Sync watches native edits; replication retains received graph data separately. Restart normally reuses the stored credential. Headless installations can provide both `AX_COMMAND_CENTER_REPLICATION_TOKEN` and `AX_COMMAND_CENTER_NODE_CONTROL` in the process environment.

![ax web --help](/screenshots/cli-help-web.png)

The selected advertised IP is used for the listener and UDP 9071 broadcast. A LAN IP is preferred over loopback when available. Authenticated local management stays on loopback. HTTPS proxy origins route to the local listener. Discovery supplies hints; authenticated enrollment grants project access. Occupied ports are reported without stopping another service.

![Initialize a project: MCP or CLI, no extras ticked](/screenshots/ax-admin-init-blade.png)

These controls require the local writable Owner session with CSRF protection. Remote client tokens cannot configure or start local node processes. Team/client credentials and project replication enrollment credentials remain separate.

![AX_VERIFY=require refuses an install it cannot check](/screenshots/cli-installer-verify.png)

These controls ship in v8.1.0.

![Settings > Ship](/screenshots/ax-admin-page-system-settings-section-ship.png)

### From another computer, with ax-admin

The same setup is available without sitting at the machine: in [`ax-admin`](/guides/remote-admin/#this-node), **Settings → Replication → This node** sets the project up as a Primary or a Replica, starts, stops and removes the service, and shows its credential. It uses the `ax_replication` tool of the remote MCP server, needs the admin grant (or a client token with `admin:nodes` for everything except the credential and connecting as a replica), and works when that server is a full build of `ax`. A service set up there is the same service this page controls. When `ax mcp remote serve` starts, it starts the saved replication service of its projects again.

![ax mcp remote --help](/screenshots/cli-help-mcp-remote.png)

## Replication access and connection status

Open **Settings → Replication** for the local node ID, Primary/Replica role, the Replica's configured Primary URL, and its last sync state. Use the setup controls above, or start/synchronize a separately configured CLI server, to populate this status. Primary lists authenticated replicas with endpoint, last seen and last successful snapshot. Online means seen within two minutes; older records are marked not seen recently.

![ax server status --help](/screenshots/cli-help-server-status.png)

A Replica must explicitly configure its Primary and project credential. Successful authenticated registration adds it automatically; no manual approval is needed. **Block node** asks for confirmation and blocks future snapshots and registration for that node ID. **Remove revoked node** removes a blocked entry from the visible list after confirmation, while preserving its revocation marker and synchronized project data. Discovery and shared-key registration cannot restore it. Revoking a node's access to one project works the same way: the project credential cannot grant that project again, and only an explicit grant from an administrator restores it. **Allow re-enrollment** explicitly clears the block, but keeps previous node credentials revoked; the Replica must pair again with the project's shared key, which issues it a new credential. UDP presence never chooses or changes the configured Primary. Client tokens (`axc_`) and node credentials (`axn_`) cannot be used interchangeably. A node has one live credential: issuing a new one revokes all earlier credentials for that node. The shared project credential is accepted only for enrollment. Once a node ID holds a live credential, the shared key alone cannot enroll under that ID again, and it never reaches snapshot, exchange or chunk routes.

![Sources finds a folder with rules on a synced Google Drive and adds it with one click](/screenshots/ax-admin-shared-routes-found.png)

Disabling or revoking access does not delete a team member's existing data. These controls govern authorization; export/import and shared/non-shared or active/inactive data selection retain their existing rules.

![Primary/Replica management in Dark](/screenshots/cc-access-nodes-dark.png)

These screenshots use synthetic public example identities and contain no working credentials.

![Settings > Status: the version of ax and the interface](/screenshots/ax-admin-page-system-settings-section-status.png)

### Saved configuration and automatic discovery

![Saved Primary configuration with a masked credential and eye/copy controls](/screenshots/cc-replication-configured.png)

The saved overview replaces setup. The credential remains masked until the Owner reveals it.

![Settings with two automatically discovered Primary candidates and an explicit selection](/screenshots/cc-primary-pairing.png)

Documentation capture with synthetic candidates; this screenshot illustrates selection before enrollment. A selected card requires the Primary’s project credential and **Connect to Primary**.

![Ax on this computer on the connect screen: a started environment with its pid, version, uptime and health](/screenshots/ax-admin-environments.png)

## Review incoming policy sources

Policy Review shows whether an incoming rule or skill is new, duplicates current
content, or replaces it. Expand an item to compare the complete incoming and
current text and see changed fields. Filter by type and effect, select several
items, and confirm a bulk accept or reject operation.

![The rule style from Cursor and from Copilot in the conflict view](/screenshots/ax-admin-shared-policy-conflict.png)

New pack and remote-share imports record their source and export time. Replication
records the contributing node, project, policy identity and snapshot revision.
Source records persist with the queue and apply only to the exact incoming text;
editing that text invalidates old attribution. Older items without source records
show an explicit unknown origin. Accepting or rejecting clears the source record
for that item. A source label is context for review, never permission to activate
policy automatically.

![Settings > Policy pack](/screenshots/ax-admin-page-system-settings-section-policy-pack.png)

### Different node versions

Replication exchanges app-version and protocol metadata without changing snapshot fingerprints. Settings shows a persistent warning when peer versions differ or an older peer does not report its version. Complete protocol 3 peers can still synchronize; a matching successful sync clears the warning. Explicitly incompatible protocols stop before applying incoming data, with an update/reconnect message. Existing local records remain intact. Ax does not automatically replace or restart another node: update the older node through your normal deployment process.

![Settings > Replication](/screenshots/ax-admin-page-system-settings-section-replication.png)
