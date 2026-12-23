#!/bin/sh
set -eu
here=$(CDPATH='' cd -- "$1" && pwd)
tools=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
restart="$tools/aloop.sh $here restart"
export SECONDS_AT_MOST=$((SECONDS_TOGETHER + 900))
modules=$([ ! -f "$here/meeting/modules.bin" ] || echo "--modules $here/meeting/modules.bin")
trap '"$tools/aloop.sh" "$here" stop; rm -f "$here/meeting/run/remote-token"' EXIT
$restart
LAB_TOKEN=$(cat "$here/meeting/run/remote-token")
export LAB_TOKEN
(sleep $((SECONDS_TOGETHER / 2)); python3 -I "$tools/ask_status.py" 14445 > "$here/meeting/status.json") &
status=0
"$here/meeting/smk37" "$here/meeting/package.fwsc" link $modules --mc420 127.0.0.1:9402 --seconds "$SECONDS_TOGETHER" || status=$?
[ ! -f "$here/meeting/symbols.txt" ] || for wanted in "${CASES:-$tools/../crates/smk37-live/cases/link.case}"; do
for poor in 0:0 0.05:0 0.05:0.05; do
  "$here/meeting/smk37" "$here/meeting/package.fwsc" run "$wanted" --mc420 127.0.0.1:9402 --between "$restart" --restart "$restart" --loss "${poor%:*}" --stalls "${poor#*:}" --out "$here/meeting/cases-$poor" || status=$?
done
done
exit $status
