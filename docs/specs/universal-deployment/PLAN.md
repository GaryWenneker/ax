# Universal deployment — implementation plan

Spec: [SPEC.md](SPEC.md) (draft). Branch: `deploy/universal-deployment`.

| Phase | Work | State |
|---|---|---|
| 1 | Analyse repository, images, release pipeline, website; write the spec | done (`c3888de`) |
| 2 | Registry + schema; templates for every platform; render/validate scripts | done (`217cbf1`) |
| 3 | Manual-only CI: `deploy-validate.yml`, `deploy-maintenance.yml`, health report | done (`55ebf65`) |
| 4 | Website: `/deploy/`, guide, navigation, Netlify headers, site tests | done (`33e7f23`) |
| 5 | Evidence, push branch, pull request | this commit |
| 6 | Owner: run *Deploy templates* (incl. smoke test) and *Deploy maintenance*; promote statuses whose checks pass | open |
| 7 | Owner: approve spec, decide the open decisions, build and deploy the site | open |

## Promoting a status

1. Run *Deploy templates* on the branch. Each job maps to registry `validation.pending` items
   (bicep build, cfn-lint, helm lint, kubeconform, tofu validate, shellcheck, Quadlet dry run).
2. For each platform whose pending checks all passed: move them to `validation.checks`, set
   `validation.status` to `passed`, `lastValidated` to the run date and `status` to `validated`.
3. `verified` needs a real deployment in the provider account (billable, owner's authorisation),
   recorded in EVIDENCE.md with date, release, region and the health/auth results. `validate.mjs`
   refuses `verified` until then.

## Release flow (once pipelines resume)

`release.yml` → `build-docs` writes `latest.txt`, then `npm run build`, which now runs
`render.mjs --bump` and `validate.mjs` before `astro build`, so the published deployment centre and
packages always match the release. The committed templates follow through the maintenance
workflow's *propose re-pin* pull request.
