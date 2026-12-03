#!/bin/sh
echo "fake claude args: $*" | head -c 300
echo
echo "token=ABCDEFGH12345SECRET"
echo '{"result":"ok token=ABCDEFGH12345SECRET","total_cost_usd":null}'
