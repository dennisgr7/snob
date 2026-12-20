#!/bin/sh
set -eu

real=/usr/local/lib/snob/snob

if [ "$(id -u)" != 0 ]; then
  exec "$real" "$@"
fi

owner=$(stat -c %u /data)
group=$(stat -c %g /data)
if [ "$owner" = 0 ]; then
  owner=10001
  group=10001
fi
uid=${PUID:-$owner}
gid=${PGID:-${PUID:-$group}}

case "$uid$gid" in
  *[!0-9]*)
    echo "snob: PUID and PGID are numbers, the ids of the user and group /data is for" >&2
    exit 2
    ;;
esac
if [ "$uid" = 0 ] || [ "$gid" = 0 ]; then
  echo "snob: never as root, which the browser refuses; set PUID and PGID to the ids /data is for" >&2
  exit 2
fi

if [ "$(stat -c %u:%g /data)" != "$uid:$gid" ]; then
  chown -R "$uid:$gid" /data
fi
if [ "$(stat -c %u /home/snob)" != "$uid" ]; then
  chown -R "$uid:$gid" /home/snob
fi

HOME=/home/snob exec setpriv --reuid="$uid" --regid="$gid" --clear-groups "$real" "$@"
