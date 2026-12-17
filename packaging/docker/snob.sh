#!/bin/sh
# `snob` in the image: the binary, run as the owner of /data and never as
# root, whoever starts it (the entrypoint, `docker exec`, a health check).
#
# Started as root, it picks the user: PUID and PGID when set (PGID defaults
# to PUID), else whoever owns /data, a bind mount's owner on the host; a
# /data root owns (a bind mount Docker made) goes to 10001, the image's user.
# /data is handed to that user, all of it, only when its top is not theirs
# already. Started as anybody else (`--user`), it runs the binary as is.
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
