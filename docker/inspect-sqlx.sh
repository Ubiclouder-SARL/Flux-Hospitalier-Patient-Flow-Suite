#!/bin/sh
R=/usr/local/cargo/registry/src/index.crates.io-1949cf8c6b5b557f

echo "=== sqlx 0.9 [features] ==="
sed -n '/^\[features\]/,/^\[\[/p' "$R"/sqlx-0.9*/Cargo.toml

echo
echo "=== migrate macro export location ==="
grep -rn "macro_export" "$R"/sqlx-macros-0.9*/src/lib.rs | head -5
grep -rn "pub use.*migrate" "$R"/sqlx-0.9*/src/lib.rs | head -10

echo
echo "=== argon2 Params::new ==="
grep -n "pub fn new" "$R/argon2-0.6.0/src/params.rs" | head -5
sed -n '/pub fn new(/,/-> Result/p' "$R/argon2-0.6.0/src/params.rs" | head -20

echo
echo "=== PasswordVerifier trait signature ==="
sed -n '/pub trait PasswordVerifier/,/^}/p' "$R/password-hash-0.6.1/src/lib.rs" | head -30
