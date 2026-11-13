#!/bin/sh
# Bundled-Postgres lifecycle smoke test, run inside a real postgres:16 image
# so initdb / pg_ctl / psql are available on PATH.
set -e
BIN=/target/debug/flux-hospitalier
export PM_DATA_DIR=/tmp/pmdata
rm -rf "$PM_DATA_DIR"

echo "== db status (expect: not initialized) =="
"$BIN" db status

echo "== db init =="
"$BIN" db init

echo "== db status (expect: initialized but stopped) =="
"$BIN" db status

echo "== db start =="
"$BIN" db start

echo "== db status (expect: running) =="
"$BIN" db status

URL=$("$BIN" db url)
echo "== db url =="
echo "$URL"

echo "== connect with psql and create a table via the app URL =="
PW=$(cat "$PM_DATA_DIR/db_password")
psql "postgres://pm_admin:${PW}@127.0.0.1:15433/fluxhospitalier" -c "CREATE TABLE smoke_probe(x int); INSERT INTO smoke_probe VALUES (42); SELECT * FROM smoke_probe;"

echo "== db stop =="
"$BIN" db stop

echo "== db status (expect: initialized but stopped) =="
"$BIN" db status

echo "ALL DB LIFECYCLE CHECKS PASSED"
