# ax parity matrix

The operations of AX-SPEC-INTELLIGENCE-001 section 3 on MCP, the CLI and REST: the mapping, or the stated exception. Generated from the capability registry. `{project}` is the project id on the remote host.

| Operation | MCP | CLI | REST |
|---|---|---|---|
| preflight (`preflight`) | `ax_preflight` | `ax preflight` | `/v1/projects/{project}/tools/ax_preflight` |
| working context (`working_context`) | `ax_session` | `ax session` | `/v1/projects/{project}/tools/ax_session` |
| sessions (`sessions`) | `ax_sessions` | `ax sessions` | `/v1/projects/{project}/tools/ax_sessions` |
| turns (`turns`) | exception: explicit turn begin and finish are CLI commands (`ax turn begin`, `ax turn finish`) for agents without MCP: over MCP and REST a turn opens at `ax_preflight` and is read through `ax_sessions` `get` | `ax turn begin`<br>`ax turn finish` | exception: explicit turn begin and finish are CLI commands (`ax turn begin`, `ax turn finish`) for agents without MCP: over MCP and REST a turn opens at `ax_preflight` and is read through `ax_sessions` `get` |
| store/recall memory (`memory`) | `ax_remember`<br>`ax_recall` | `ax remember`<br>`ax recall` | `/v1/projects/{project}/tools/ax_remember`<br>`/v1/projects/{project}/tools/ax_recall` |
| rules (`rules`) | `ax_rules` | `ax policy match` | `/v1/projects/{project}/tools/ax_rules` |
| skills (`skills`) | `ax_skill` | `ax policy skill` | `/v1/projects/{project}/tools/ax_skill` |
| specifications (`specifications`) | `ax_specs` | `ax specs` | `/v1/projects/{project}/tools/ax_specs` |
| plans (`plans`) | `ax_specs action=plan` | `ax specs plan` | `POST /v1/projects/{project}/tools/ax_specs` with `{"action":"plan"}` |
| graph (`graph`) | `ax_explore`<br>`ax_node`<br>`ax_search`<br>`ax_callers`<br>`ax_callees`<br>`ax_impact` | `ax explore`<br>`ax node`<br>`ax query`<br>`ax callers`<br>`ax callees`<br>`ax impact` | `/v1/projects/{project}/tools/ax_explore`<br>`/v1/projects/{project}/tools/ax_node`<br>`/v1/projects/{project}/tools/ax_search`<br>`/v1/projects/{project}/tools/ax_callers`<br>`/v1/projects/{project}/tools/ax_callees`<br>`/v1/projects/{project}/tools/ax_impact` |
| architecture (`architecture`) | `ax_insights`<br>`ax_report` | `ax insights`<br>`ax report` | `/v1/projects/{project}/tools/ax_insights`<br>`/v1/projects/{project}/tools/ax_report` |
| Learned Memory queries and authorised management (`learned_memory`) | `ax_learned_memory` | `ax learned-memory` | `/v1/projects/{project}/tools/ax_learned_memory` |
| discovery (`discovery`) | `ax_capabilities` | `ax capabilities` | `/v1/projects/{project}/capabilities` |
| health (`health`) | `ax_status` | `ax status` | `/v1/projects/{project}/tools/ax_status` |
| sync (`sync`) | `ax_sync` | `ax sync` | `/v1/projects/{project}/tools/ax_sync` |

Deferred operations (not built; a call answers `unsupported`):

- `ax_learned_memory` action `models_list` (proposed CLI words after ax: learned-memory models list): P09, feasibility not measured (OD-26)
- `ax_learned_memory` action `models_activate` (proposed CLI words after ax: learned-memory models activate): P09, feasibility not measured (OD-26)
- `ax_learned_memory` action `models_rollback` (proposed CLI words after ax: learned-memory models rollback): P09, feasibility not measured (OD-26)
- `ax_learned_memory` action `query` (proposed CLI words after ax: learned-memory query): P10, feasibility not measured (OD-26)
- `ax_learned_memory` action `benchmark` (proposed CLI words after ax: learned-memory benchmark): P15, feasibility not measured (OD-26)
- `ax_learned_memory` action `enable` (proposed CLI words after ax: learned-memory enable): P13.A, machine decides, project restricts (ADR-007): learned memory is switched on with `ax settings set` on the machine (OD-36), and AX Admin can switch it off for a project (P13.A), not by an agent call
- `ax_learned_memory` action `disable` (proposed CLI words after ax: learned-memory disable): P13.A, machine decides, project restricts (ADR-007): learned memory is switched on with `ax settings set` on the machine (OD-36), and AX Admin can switch it off for a project (P13.A), not by an agent call

Unsupported operations (not built and not planned; a call answers `unsupported`):

- `ax_learned_memory` action `doctor` (proposed CLI words after ax: learned-memory doctor): `status` and `hardware` report what a doctor would (P12 decision 3)
