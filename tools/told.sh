#!/bin/sh
set -eu
[ $# = 2 ] || { echo "usage: JIELI_TOOLCHAIN=folder tools/told.sh <SMK-420 checkout> <symbols.txt>" >&2; exit 2; }
work=$(mktemp -d)
trap 'rm -r "$work"' EXIT
fields="there session state volume length tempo count rest at_ms start"
{
  echo '#include "instrument/controls/lights.h"'
  echo '#define offsetof(t, m) __builtin_offsetof(t, m)'
  echo 'char told_ms[1 + offsetof(instrument_t, ms)];'
  for field in $fields; do echo "char told_$field[1 + offsetof(instrument_t, far.$field)];"; done
} > "$work/told.c"
"$JIELI_TOOLCHAIN/pi32v2/bin/clang" -target pi32v2 -mcpu=r3 -mfprev1 -Os -fno-builtin -fno-common -w -DINSTRUMENT_ON_KEYBOARD -I"$1" -I"$1/firmware/hal" -I"$1/firmware/src" -c "$work/told.c" -o "$work/told.o"
base=$(awk '$NF == "instrument" { print $1 }' "$2")
[ -n "$base" ] || { echo "$2 has no instrument" >&2; exit 1; }
"$JIELI_TOOLCHAIN/common/bin/objdump" -t "$work/told.o" | awk '$NF ~ /^told_/ { print $(NF-1), $NF }' > "$work/sizes"
[ -s "$work/sizes" ]
sed -i '/ told_[a-z_]*$/d' "$2"
while read -r size name; do printf '%08x g told 00000000 %s\n' $((0x$base + 0x$size - 1)) "$name"; done < "$work/sizes" >> "$2"
