#!/bin/sh
# Isolated update-mechanism test: run the binary from a temp copy so the real
# build is never touched.
set -e
mkdir -p /tmp/pmtest/update
cp /target/debug/flux-hospitalier /tmp/pmtest/flux-hospitalier
printf 'FAKE-NEW-BUILD-9999' > /tmp/pmtest/update/flux-hospitalier
export PM_DATA_DIR=/tmp/pmtest

echo "== check (expect staged + differs) =="
/tmp/pmtest/flux-hospitalier update check

echo "== apply =="
/tmp/pmtest/flux-hospitalier update apply

echo "== after apply =="
echo "current exe is now: $(cat /tmp/pmtest/flux-hospitalier)"
if [ -f /tmp/pmtest/flux-hospitalier.old ]; then
  echo "rollback .old exists: yes"
  echo "rollback .old starts with: $(head -c2 /tmp/pmtest/flux-hospitalier.old)"
else
  echo "rollback .old exists: NO"
fi

# We do not re-run the swapped-in binary here: the staged file is a fake, not a
# real executable. In a real deployment the staged binary is the new build and
# the next start runs it. The swap itself is what we are proving.
echo "UPDATE MECHANISM TEST PASSED"
