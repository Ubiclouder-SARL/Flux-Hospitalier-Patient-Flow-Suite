#!/bin/sh
# Runs the dev server in Docker, reachable from other machines on the LAN.
#
# Why this script exists: the certificate's subject list is built from what the
# server process can see, and inside a container that is the container's own
# hostname and bridge IP — never the host machine's name. Start it without
# --host and every client that reaches it by machine name gets
# SSL_ERROR_BAD_CERT_DOMAIN, no matter how correctly the CA was imported.
#
# So the LAN names must be stated here, explicitly, at run time.
#
#   sh docker/serve-lan.sh
#
# Adjust HOSTS to this machine's name and the addresses clients actually use.
# localhost, 127.0.0.1 and ::1 are always on the certificate; no need to list them.

set -e

# Git Bash rewrites POSIX-looking paths into Windows ones, which turns `-w /src`
# into a bogus `C:\Program Files\Git\src`. Stop that; harmless on every other shell.
MSYS_NO_PATHCONV=1
export MSYS_NO_PATHCONV

# How this machine is known: hostname, LAN address, VPN address.
HOSTS="UBIVICTUS 192.168.1.87 100.107.86.38"

IMAGE=pm-builder
NAME=pm-8443
DB="postgres://pm:pm-dev@host.docker.internal:5433/fluxhospitalier"

# Docker on Windows wants the host path in Windows form. `pwd -W` gives it under
# Git Bash; plain `pwd` is right everywhere else.
SRC="$(cd "$(dirname "$0")/.." && pwd -W 2>/dev/null || pwd)"

# Repeat --host once per name; clap takes them as a list.
ARGS=""
for h in $HOSTS; do
    ARGS="$ARGS --host $h"
done

docker rm -f "$NAME" >/dev/null 2>&1 || true

# The source tree is mounted, not baked in: rust-embed is compiled without
# debug-embed, so in the debug profile assets are read from disk at run time.
# Without this mount the server answers "The interface has not been built".
# shellcheck disable=SC2086
docker run -d --name "$NAME" \
    -p 8443:8443 \
    --add-host=host.docker.internal:host-gateway \
    -v "$SRC:/src" \
    -v pm-cargo-target:/target \
    -w /src \
    "$IMAGE" \
    /target/debug/flux-hospitalier --database-url "$DB" serve $ARGS

sleep 6
docker ps --filter "name=$NAME" --format '{{.Names}}  {{.Status}}  {{.Ports}}'

echo
echo "== subject alternative names actually served =="
echo | openssl s_client -connect 127.0.0.1:8443 2>/dev/null \
    | openssl x509 -noout -ext subjectAltName 2>/dev/null

echo
echo "== the anchor we hand out validates each name? =="
CA=/target/debug/tls/ca.pem
for h in $HOSTS; do
    # openssl only matches -verify_hostname against dNSName entries. An IP literal
    # needs -verify_ip, or it reports a mismatch against a certificate that is in
    # fact correct. Pick the check by what the entry actually is.
    case "$h" in
        *[0-9]:*[0-9]*) check="-verify_ip $h" ;;
        *.*.*)            check="-verify_ip $h" ;;
        *)               check="-verify_hostname $h" ;;
    esac
    printf '  %-18s ' "$h"
    docker exec "$NAME" sh -c \
        "echo | openssl s_client -connect 127.0.0.1:8443 -servername localhost -CAfile $CA -verify_return_error $check 2>&1 | grep -oE 'Verify return code: [0-9]+ \([a-z ]+\)' | head -1" \
        || echo "could not check"
done

echo
echo "Distribute the anchor with: docker cp $NAME:$CA ./ca.pem"
echo "Then on each Windows client: ca trust-script, and import into Firefox separately."
