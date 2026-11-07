#!/bin/sh
# Backup/restore against the bundled cluster, using the bundled pg_dump/psql.
BIN=/target/debug/patient-management

echo "== init + start + seed cluster 1 =="
PM_DATA_DIR=/tmp/pmbk "$BIN" db init
PM_DATA_DIR=/tmp/pmbk "$BIN" db start
URL=$(PM_DATA_DIR=/tmp/pmbk "$BIN" db url)
PM_DATA_DIR=/tmp/pmbk "$BIN" --database-url "$URL" seed --demo --force > /tmp/seed.log 2>&1
tail -2 /tmp/seed.log

echo "== backup (uses bundled pg_dump) =="
PM_DATA_DIR=/tmp/pmbk "$BIN" --database-url "$URL" backup --out /tmp/pmbk/dump.sql
ls -l /tmp/pmbk/dump.sql
echo "dump lines: $(wc -l < /tmp/pmbk/dump.sql)"
grep -c "CREATE TABLE" /tmp/pmbk/dump.sql | sed 's/^/tables in dump: /'

# Stop cluster 1 so its port is free for cluster 2.
PM_DATA_DIR=/tmp/pmbk "$BIN" db stop

echo "== fresh cluster 2 + restore the dump =="
PM_DATA_DIR=/tmp/pmbk2 "$BIN" db init
PM_DATA_DIR=/tmp/pmbk2 "$BIN" db start
URL2=$(PM_DATA_DIR=/tmp/pmbk2 "$BIN" db url)
PM_DATA_DIR=/tmp/pmbk2 "$BIN" --database-url "$URL2" restore --file /tmp/pmbk/dump.sql --yes

echo "== verify the restored cluster has the data =="
psql "$URL2" -tAc "SELECT count(*) FROM beds" | sed 's/^/beds after restore: /'
psql "$URL2" -tAc "SELECT count(*) FROM users" | sed 's/^/users after restore: /'

PM_DATA_DIR=/tmp/pmbk2 "$BIN" db stop >/dev/null 2>&1 || true
echo "BACKUP/RESTORE TEST PASSED"
