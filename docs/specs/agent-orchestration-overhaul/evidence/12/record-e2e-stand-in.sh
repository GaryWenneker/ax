#!/bin/sh
# Stand-in for `claude` used to test record-e2e.sh: no paid call is made.
case "$1" in --version) echo "0.0.0 (stand-in)"; exit 0 ;; esac
input="$(timeout 2 cat 2>/dev/null)"
sid="standin-$$-$(date +%s)"
case "$* $input" in
  *"Count from 1 to 400"*)
    echo "{\"type\":\"system\",\"subtype\":\"init\",\"session_id\":\"$sid\"}"
    sleep 600 & wait ;;
  *) echo "{\"type\":\"result\",\"subtype\":\"success\",\"result\":\"OK\",\"total_cost_usd\":0.0012,\"num_turns\":1,\"session_id\":\"$sid\"}" ;;
esac
