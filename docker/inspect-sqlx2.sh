#!/bin/sh
R=/usr/local/cargo/registry/src/index.crates.io-1949cf8c6b5b557f

echo "=== sqlx features: migrate / macros tail ==="
sed -n '/^\[features\]/,/^\[lib\]/p' "$R"/sqlx-0.9*/Cargo.toml | grep -A6 -E '^(migrate|macros) ='

echo
echo "=== sqlx lib.rs: how migrate is re-exported ==="
grep -n -B3 "migrate" "$R"/sqlx-0.9*/src/lib.rs | head -40

echo
echo "=== sqlx-macros: migrate macro gating ==="
grep -n -B4 "pub fn migrate" "$R"/sqlx-macros-0.9*/src/lib.rs | head -30

echo
echo "=== argon2 Params::new signature ==="
grep -n -A8 "pub fn new" "$R/argon2-0.6.0/src/params.rs" | head -25

echo
echo "=== PasswordVerifier trait ==="
grep -n -A12 "pub trait PasswordVerifier" "$R/password-hash-0.6.1/src/verifier.rs" 2>/dev/null | head -25
grep -rn -A12 "pub trait PasswordVerifier" "$R/password-hash-0.6.1/src/" 2>/dev/null | head -25
