#!/bin/sh
# Starts a public Coven node inside the container (see ../Dockerfile).
set -eu

port="${PORT:-7878}"
url="${PUBLIC_URL:-}"
if [ -z "$url" ] && [ -n "${RAILWAY_PUBLIC_DOMAIN:-}" ]; then
  url="https://${RAILWAY_PUBLIC_DOMAIN}"
fi

set -- gather --serve --public --data /data --listen 0.0.0.0 --port "$port" --trust-proxy
if [ -n "$url" ]; then
  host="${url#*://}"
  host="${host%%/*}"
  set -- "$@" --public-url "$url" --host "$host"
fi
if [ -n "${ALLOW_ORIGIN:-}" ]; then
  set -- "$@" --allow-origin "$ALLOW_ORIGIN"
fi

echo "coven $*"
exec coven "$@"
