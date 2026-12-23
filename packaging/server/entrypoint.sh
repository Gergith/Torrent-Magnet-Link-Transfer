#!/bin/sh
# Runs as PUID:PGID, so the torrent app can read and delete the files we leave.
set -eu
if [ "$(id -u)" != 0 ]; then
  exec link-relay-server "$@"
fi
uid=${PUID:-1000} gid=${PGID:-1000}
mkdir -p "$LINK_RELAY_WATCH_FOLDER"
chown -R "$uid:$gid" "$LINK_RELAY_DATA"
# Docker creates missing folders as root. Leave one that someone set up alone.
if [ "$(stat -c %u "$LINK_RELAY_WATCH_FOLDER")" = 0 ]; then
  chown "$uid:$gid" "$LINK_RELAY_WATCH_FOLDER"
fi
exec setpriv --reuid "$uid" --regid "$gid" --clear-groups link-relay-server "$@"
