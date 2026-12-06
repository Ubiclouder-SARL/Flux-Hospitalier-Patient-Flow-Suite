#!/bin/sh
# Brings up the patientmanagement stack and proves the certificate is right.
#
# Thin wrapper over `docker compose up`: the compose file is the single source of
# truth for what runs. This exists because starting the app without the LAN names
# on the certificate is the trap that costs the most time — the server then
# refuses every client that arrives by machine name with SSL_ERROR_BAD_CERT_DOMAIN,
# no matter how correctly the CA was imported. So we start the stack and read back
# what it actually put on the wire.
#
#   sh docker/serve-lan.sh
#
# LAN names come from PM_HOSTS (compose reads .env). Override for a different box:
#
#   PM_HOSTS="monserveur 10.0.0.5" sh docker/serve-lan.sh
set -e

MSYS_NO_PATHCONV=1
export MSYS_NO_PATHCONV

cd "$(dirname "$0")/.."

# The container started by a bare `docker run` holds the name compose wants.
docker rm -f pm-8443 >/dev/null 2>&1 || true

docker compose up -d --build

sleep 8
docker compose ps

echo
echo "== subject alternative names actually served =="
echo | openssl s_client -connect 127.0.0.1:8443 2>/dev/null \
    | openssl x509 -noout -ext subjectAltName 2>/dev/null

echo
echo "== the anchor we hand out validates each name? =="
# localhost/loopback are always on the certificate, so they are checked too.
for h in localhost 127.0.0.1 ${PM_HOSTS:-UBIVICTUS 192.168.1.87 100.107.86.38}; do
    # openssl matches -verify_hostname only against dNSName entries. An IP
    # literal needs -verify_ip, or it reports a mismatch against a certificate
    # that lists it correctly as an iPAddress SAN.
    case "$h" in
        *[0-9]:*[0-9]*) check="-verify_ip $h" ;;
        *.*.*)           check="-verify_ip $h" ;;
        *)              check="-verify_hostname $h" ;;
    esac
    printf '  %-18s ' "$h"
    docker exec pm-8443 sh -c \
        "echo | openssl s_client -connect 127.0.0.1:8443 -servername localhost -CAfile /target/debug/tls/ca.pem -verify_return_error $check 2>&1 | grep -oE 'Verify return code: [0-9]+ \([a-z ]+\)' | head -1" \
        || echo "could not check"
done

echo
echo "Open: https://localhost:8443  (https, not http — see the note in docker-compose.yml)"
