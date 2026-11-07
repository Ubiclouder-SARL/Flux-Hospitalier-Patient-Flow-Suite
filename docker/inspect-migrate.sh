#!/bin/sh
R=/usr/local/cargo/registry/src/index.crates.io-1949cf8c6b5b557f

echo "=== sqlx_macros re-exports inside sqlx ==="
grep -n "sqlx_macros" "$R/sqlx-0.9.0/src/lib.rs"

echo
echo "=== macros exported by sqlx-macros ==="
grep -n "pub fn " "$R/sqlx-macros-0.9.0/src/lib.rs" | head -20

echo
echo "=== sqlx-core migrate: public surface ==="
grep -rn "^pub use \|^pub struct \|^pub fn " "$R"/sqlx-core-0.9.0/src/migrate/*.rs | head -40

echo
echo "=== Migrator constructors ==="
grep -rn "impl Migrator" -A 30 "$R"/sqlx-core-0.9.0/src/migrate/migrator.rs 2>/dev/null | grep -n "pub fn \|pub const fn " | head -20
