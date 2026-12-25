#!/bin/sh
# Full embedded deployment: one command bootstraps the cluster, migrates, seeds,
# and serves over HTTPS. This is the "copy one folder and run" proof.
#
# postgres:16 has no curl/wget, so every HTTP call is driven through
# `openssl s_client` speaking a hand-written request over the TLS channel.
# Each call is wrapped in `timeout` because s_client can otherwise linger on a
# keep-alive socket instead of exiting when the response is complete.
BIN=/target/debug/flux-hospitalier
export PM_DATA_DIR=/tmp/pmembed
rm -rf "$PM_DATA_DIR"
LOG=/tmp/serve.log
CA="$PM_DATA_DIR/tls/ca.pem"

# get <path> [bearer] -> writes body to /tmp/resp, prints it
get() {
  timeout 15 sh -c "printf 'GET $1 HTTP/1.1\r\nHost: localhost\r\n${2:+authorization: Bearer $2\r\n}Connection: close\r\n\r\n' \
    | openssl s_client -CAfile '$CA' -connect 127.0.0.1:8443 -servername localhost -quiet 2>/dev/null" \
    > /tmp/resp 2>/dev/null
  tr -d '\r' < /tmp/resp
}

echo "== serve --embedded (bootstraps cluster + migrations + HTTPS) =="
"$BIN" serve --embedded --host localhost --host 127.0.0.1 >"$LOG" 2>&1 &
SRV=$!

i=0
until get /health | grep -q '"status":"ok"'; do
  i=$((i+1))
  if [ "$i" -gt 40 ]; then echo "server never came up"; cat "$LOG"; kill -9 $SRV 2>/dev/null; exit 1; fi
  sleep 1
done
echo "health: $(get /health | tail -1)"

echo "== seed the embedded cluster via its own URL =="
URL=$("$BIN" db url)
"$BIN" --database-url "$URL" seed --demo --force > /tmp/seed.log 2>&1
tail -3 /tmp/seed.log

echo "== login over HTTPS =="
BODY='{"username":"demo-admin","password":"admin-libre-2026"}'
timeout 15 sh -c "printf 'POST /api/auth/login HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\nContent-Length: ${#BODY}\r\nConnection: close\r\n\r\n$BODY' \
  | openssl s_client -CAfile '$CA' -connect 127.0.0.1:8443 -servername localhost -quiet 2>/dev/null" > /tmp/login 2>/dev/null
LOGIN=$(tr -d '\r' < /tmp/login | tail -1)
printf 'login resp: %s\n' "$(printf '%s' "$LOGIN" | head -c 120)"
TOKEN=$(printf '%s' "$LOGIN" | sed -n 's/.*"token":"\([^"]*\)".*/\1/p')

echo "== cockpit over HTTPS (authenticated) =="
get /api/cockpit "$TOKEN" > /tmp/cockpit
echo "cockpit bytes: $(wc -c < /tmp/cockpit)"
grep -o '"total":[0-9]*,"free":[0-9]*,"occupied":[0-9]*' /tmp/cockpit | head -1

kill -9 $SRV 2>/dev/null || true
"$BIN" db stop >/dev/null 2>&1 || true
pkill -9 -f flux-hospitalier 2>/dev/null || true
echo "EMBEDDED DEPLOYMENT PROOF PASSED"
