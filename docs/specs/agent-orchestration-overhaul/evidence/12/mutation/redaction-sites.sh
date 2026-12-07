#!/bin/bash
# Call-site mutation for redaction: one site at a time, the redactor call is
# replaced by an identity, and the ax-orchestrator tests must fail.
set -u
S=${S:?set S to a scratch directory}
W=${W:-$S/mut-wt}
export CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0 AX_SKIP_WEB_BUILD=1 CARGO_TARGET_DIR=${T:-$S/mut-target}
cd $W
cat >> crates/ax-orchestrator/src/lib.rs <<'RS'
#[doc(hidden)]
pub fn mut_noredact(s: &str) -> String { s.to_string() }
#[doc(hidden)]
pub fn mut_noredact_json(v: &serde_json::Value) -> serde_json::Value { v.clone() }
RS
git -c core.hooksPath=/dev/null commit -qam "mutation helpers" 
out=${OUT:-$S/redact-sites.txt}; : > $out
grep -nE "crate::redact\(|ax_utils::redact::redact_json\(" crates/ax-orchestrator/src/*.rs | grep -v "fn redact" | while IFS=: read -r file line _; do
  git checkout -q -- .
  sed -i "${line}s/crate::redact(/crate::mut_noredact(/; ${line}s/ax_utils::redact::redact_json(/crate::mut_noredact_json(/" "$file"
  if git diff --quiet; then echo "$file:$line NOT-MUTATED" >> $out; continue; fi
  if ! cargo build -q -p ax-orchestrator --tests > $S/rs-build.log 2>&1; then echo "$file:$line UNVIABLE" >> $out; continue; fi
  if cargo test -q -p ax-orchestrator > $S/rs-test.log 2>&1; then
    echo "$file:$line SURVIVED" >> $out
  else
    echo "$file:$line CAUGHT by $(grep -E '^    [a-z_:]+$' $S/rs-test.log | head -3 | tr -d ' ' | tr '\n' ',')" >> $out
  fi
done
git checkout -q -- .
echo DONE >> $out
