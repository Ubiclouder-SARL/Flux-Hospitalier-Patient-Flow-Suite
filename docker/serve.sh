#!/bin/sh
# Entrypoint for the application container.
#
# The certificate's subject list has to be stated, not discovered. Inside a
# container the process sees the container's own hostname and bridge IP, never
# the host machine's name, so a client that arrives at the machine by name is
# refused with SSL_ERROR_BAD_CERT_DOMAIN no matter how correctly the CA was
# imported. The names therefore come in through PM_HOSTS and are expanded into
# repeated --host flags here.
#
# localhost, 127.0.0.1 and ::1 are always on the certificate; no need to list
# them. Space-separated list, e.g. "UBIVICTUS 192.168.1.87".
set -e

BIN=/target/debug/flux-hospitalier

ARGS=""
# shellcheck disable=SC2086  # word splitting on PM_HOSTS is the point
for h in $PM_HOSTS; do
    ARGS="$ARGS --host $h"
done

if [ -n "$PM_HOSTS" ]; then
    echo "certificate hosts: localhost, 127.0.0.1, ::1$ARGS"
fi

# shellcheck disable=SC2086  # $ARGS must expand to separate flags
exec "$BIN" --database-url "$PM_DATABASE_URL" serve $ARGS
