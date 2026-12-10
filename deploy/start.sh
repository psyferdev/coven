#!/bin/sh
# Starts a public Coven node inside the container (see ../Dockerfile).
set -eu

port="${PORT:-7878}"
url="${PUBLIC_URL:-}"
if [ -z "$url" ] && [ -n "${RAILWAY_PUBLIC_DOMAIN:-}" ]; then
  url="https://${RAILWAY_PUBLIC_DOMAIN}"
fi

set -- gather --serve --public --data /data --listen 0.0.0.0 --port "$port" --trust-proxy
# Railway's deploy health check sends `Host: healthcheck.railway.app`; the node
# refuses host names it doesn't know (its DNS-rebinding guard), so allow it.
if [ -n "${RAILWAY_ENVIRONMENT_NAME:-}${RAILWAY_PROJECT_ID:-}" ]; then
  set -- "$@" --host healthcheck.railway.app
fi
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
