#!/bin/sh
set -eu
[ $# = 2 ] || { echo "usage: tools/aloop.sh <folder with mc-420 and meeting/aloop> start|stop|restart" >&2; exit 2; }
here=$(CDPATH='' cd -- "$1" && pwd)
run=$here/meeting/run
rig=$here/meeting/rig
program="$here/meeting/aloop --config $rig/aloop.conf"
answers() { python3 -I -c 'import socket
s = socket.create_connection(("127.0.0.1", 9402), 1)'; }
stop() {
  for pid in $(pgrep -xf "$program"); do
    kill -INT "$pid"
    for _ in $(seq 1 100); do kill -0 "$pid" 2> /dev/null || break; sleep 0.1; done
  done
}
start() {
  mkdir -p "$run"
  touch "$run/lab-keyboard"
  [ -s "$run/remote-token" ] || (umask 077; head -c 64 /dev/urandom | sha256sum | cut -c1-32 > "$run/remote-token")
  mkdir -p "$rig"
  rm -f "$rig/apc.fifo"
  mkfifo "$rig/apc.fifo"
  [ -f "$here/meeting/quiet.wav" ] || python3 -I -c 'import random, sys, wave
w = wave.open(sys.argv[1], "wb")
w.setparams((1, 2, 48000, 0, "NONE", ""))
r = random.Random(1)
w.writeframes(b"".join(r.randint(-60, 60).to_bytes(2, "little", signed=True) for _ in range(96000)))' "$here/meeting/quiet.wav"
  KO_AUDIO_CORE=${KO_AUDIO_CORE:-2} KO_USER_CORE=${KO_USER_CORE:-3} setsid nohup sh "$here/mc-420/tools/ko-sync/run.sh" "$here/meeting/aloop" "$rig" "${SECONDS_AT_MOST:-3000}" KO_RUN_DIR="$run" KO_APC_FIFO="$rig/apc.fifo" KO_INPUT_WAV="$here/meeting/quiet.wav" > "$here/meeting/rig.txt" 2>&1 < /dev/null &
  for _ in $(seq 1 150); do
    sleep 0.2
    if pgrep -xf "$program" > /dev/null && answers 2> /dev/null; then return 0; fi
  done
  tail -5 "$here/meeting/rig.txt" >&2
  echo "the MC-420's program did not start" >&2
  return 1
}
case $2 in
  start) start ;;
  stop) stop ;;
  restart) stop; start ;;
  *) echo "start, stop or restart" >&2; exit 2 ;;
esac
