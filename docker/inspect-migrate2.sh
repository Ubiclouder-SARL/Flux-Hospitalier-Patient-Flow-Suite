#!/bin/sh
R=/usr/local/cargo/registry/src/index.crates.io-1949cf8c6b5b557f
echo "=== sqlx lib.rs lines 68-92 (cfg gating) ==="
sed -n '68,92p' "$R/sqlx-0.9.0/src/lib.rs"

echo
echo "=== migrate macro body (what it returns) ==="
sed -n '60,90p' "$R/sqlx-macros-0.9.0/src/lib.rs"
