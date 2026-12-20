#!/usr/bin/env bash
set -uo pipefail
said=$(mktemp)
openbox --sm-disable >/dev/null 2>"$said" &
for _ in $(seq 100); do
  if xprop -root _NET_SUPPORTING_WM_CHECK 2>/dev/null | grep -q "window id"; then
    rm -f "$said"
    exec "$@"
  fi
  sleep 0.1
done
echo "with-a-window-manager: no window manager answered on the display in 10 s; openbox said:" >&2
cat "$said" >&2
rm -f "$said"
exit 1
