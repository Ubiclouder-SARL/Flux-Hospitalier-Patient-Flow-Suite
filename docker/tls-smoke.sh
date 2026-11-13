#!/bin/sh
# End-to-end TLS smoke test for the native (linux) build.
# Starts the server with TLS against the dev DB, then verifies the chain.
set -e
BIN=/target/debug/flux-hospitalier
DB="postgres://pm:pm-dev@host.docker.internal:5433/fluxhospitalier"

cd /target/debug

echo "== starting TLS server =="
"$BIN" --database-url "$DB" serve --host localhost --host 127.0.0.1 --host host.docker.internal &
SRV=$!
sleep 4

CA=/target/debug/tls/ca.pem
echo "== CA present? =="
ls -l "$CA"

echo "== curl WITH the CA (should succeed) =="
curl -sS --cacert "$CA" https://localhost:8443/health && echo ""

echo "== curl SPA root WITH the CA =="
curl -sS --cacert "$CA" https://localhost:8443/ | head -c 120
echo ""

echo "== verify chain with openssl =="
echo | openssl s_client -CAfile "$CA" -connect 127.0.0.1:8443 -servername localhost 2>/dev/null | grep -E "Verify return code|subject=|issuer=" | head -6

echo "== curl WITHOUT the CA (should FAIL: untrusted) =="
if curl -sS https://localhost:8443/health 2>/dev/null; then
  echo "PROBLEM: untrusted connection was accepted"
else
  echo "OK: untrusted CA rejected as expected"
fi

kill $SRV 2>/dev/null || true
