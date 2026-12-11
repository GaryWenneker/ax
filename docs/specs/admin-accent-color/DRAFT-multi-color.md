# Draft: a seventh accent, Multi color

Status: draft, not approved. The approved spec in this folder names six accents and is left as it is.

## Request

"Ik wil ook extra accent color: multi color met veel kleuren" (Gary, 2026-12-10).

## What changes

- The picker offers a seventh variant, `multi` ("Multi color"). The stored key and the fallback to lime are unchanged.
- With `multi`, every navigation group has its own accent: home lime, policy violet, agents orange, code cyan, reference pink, activity yellow, system blue. The table is `PILLAR_ACCENTS` in `crates/ax-admin/web-ui/src/accentModel.ts`.
- The sidebar shows each group in its color. The open page takes the color of its group: the shell sets `data-pillar` on the root element.
- Where no group applies (the connect screen), `multi` is lime.
- Every group color meets the thresholds of the approved spec (accent 7:1 on the dark surfaces, 4.5:1 on the light ones; dim and ink 4.5:1). `accentModel.test.ts` checks this and that the table and `design.css` agree.

## Not changed

State colors (ok, warning, error, information) and the six existing accents.
