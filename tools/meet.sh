#!/bin/sh
set -eu
here=$1
cd "$here"
rig=$here/meeting/rig
mkdir -p "$here/meeting/run"
touch "$here/meeting/run/lab-keyboard"
head -c 64 /dev/urandom | sha256sum | cut -c1-32 > "$here/meeting/run/remote-token"
KO_AUDIO_CORE=2 KO_USER_CORE=3 setsid sh mc-420/tools/ko-sync/run.sh "$here/meeting/aloop" "$rig" $((SECONDS_TOGETHER + 150)) KO_RUN_DIR="$here/meeting/run" > meeting/rig.txt 2>&1 &
sleep 8
(sleep $((SECONDS_TOGETHER / 2 + 10)); python3 -I "$(dirname "$0")/ask_status.py" 14445 > meeting/status.json) &
status=0
LAB_TOKEN=$(cat "$here/meeting/run/remote-token") meeting/smk37 meeting/package.fwsc link $([ -f meeting/modules.bin ] && echo --modules meeting/modules.bin) --mc420 127.0.0.1:9402 --seconds "$SECONDS_TOGETHER" || status=$?
rm -f "$here/meeting/run/remote-token"
pkill -INT -f "meeting/aloop --config" || true
exit $status
