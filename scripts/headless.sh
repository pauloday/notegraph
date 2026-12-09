#!/bin/bash
# Runs notegraph on FILE in a headless sway session, runs each STEP (a
# shell command, e.g. a wtype call) in turn and takes a screenshot after
# each one: OUTDIR/s1.png, s2.png, ...
#
#   cargo build --release
#   scripts/headless.sh notes.canvas /tmp/shots "sleep 1" "wtype -k Down" \
#       "wtype -s 150 'hello' -s 200"
#
# Needs sway, grim and wtype. A step may use $SWAYSOCK (swaymsg) and the
# app's pid in $P. The app's output and sway's errors are printed at the end.
set -u
if [ $# -lt 2 ]; then
    sed -n '2,12p' "$0" | sed 's/^# \{0,1\}//'
    exit 2
fi
FILE=$1 OUT=$2
shift 2
ROOT=$(cd "$(dirname "$0")/.." && pwd)
BIN=${NOTEGRAPH_BIN:-$ROOT/target/release/notegraph}
mkdir -p "$OUT"
export XDG_RUNTIME_DIR=$(mktemp -d)
chmod 700 "$XDG_RUNTIME_DIR"
export WLR_BACKENDS=headless WLR_LIBINPUT_NO_DEVICES=1 WLR_RENDERER=pixman
printf 'output HEADLESS-1 resolution 1600x900\ndefault_border none\nseat seat0 fallback yes\n' \
    > "$XDG_RUNTIME_DIR/sway.cfg"
sway -c "$XDG_RUNTIME_DIR/sway.cfg" > "$XDG_RUNTIME_DIR/sway.log" 2>&1 &
for _ in $(seq 50); do
    ls "$XDG_RUNTIME_DIR"/wayland-? > /dev/null 2>&1 && break
    sleep 0.1
done
export WAYLAND_DISPLAY=$(basename "$(ls "$XDG_RUNTIME_DIR"/wayland-? | head -1)")
export SWAYSOCK=$(ls "$XDG_RUNTIME_DIR"/sway-ipc.*.sock 2> /dev/null | head -1)
"$BIN" "$FILE" > "$XDG_RUNTIME_DIR/app.log" 2>&1 &
export P=$!
sleep 2
n=0
for step in "$@"; do
    eval "$step"
    sleep 0.4
    n=$((n + 1))
    grim "$OUT/s$n.png"
done
cat "$XDG_RUNTIME_DIR/app.log"
grep -i 'error' "$XDG_RUNTIME_DIR/sway.log" | grep -v Xwayland | tail -10
kill "$P" 2> /dev/null
sleep 0.3
pkill -f "sway -c $XDG_RUNTIME_DIR"
wait 2> /dev/null
rm -rf "$XDG_RUNTIME_DIR"
