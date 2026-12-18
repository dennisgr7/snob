#!/usr/bin/env bash
# Runs a command on the display it is started on, under `xvfb-run`, once a
# window manager answers there: openbox focuses each window as it opens, and
# the app plays a reel only while its window is looked at. Xvfb alone
# focuses nothing. What openbox says is kept, and printed when it does not
# answer in 10 s.
#
# The one home of this: .github/workflows/desktop.yml, tools/ci/desktop.sh
# and `cargo xtask` (the harness's step) run it.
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
