#!/bin/sh
set -eu
here=$1
cd "$here"
mkdir -p /run/aloop
head -c 64 /dev/urandom | sha256sum | cut -c1-32 > /run/aloop/remote-token
touch /run/aloop/lab-keyboard
sh mc-420/tools/ko-sync/run.sh "$here/meeting/aloop" "$here/meeting/rig" $((SECONDS_TOGETHER + 150)) KO_PORT_OFFSET=0 > meeting/rig.txt 2>&1 &
sleep 8
status=0
LAB_TOKEN=$(cat /run/aloop/remote-token) meeting/smk37 meet meeting/package.fwsc --modules meeting/modules.bin --mc420 127.0.0.1:9402 --seconds "$SECONDS_TOGETHER" || status=$?
pkill -INT -f "meeting/aloop --config" || true
wait || true
exit $status
