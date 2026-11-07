#!/bin/sh
# Second pass: argon2 0.6 exports, verification API, and where SaltString lives.
R=/usr/local/cargo/registry/src/index.crates.io-1949cf8c6b5b557f

echo "=== argon2 full [features] ==="
sed -n '/^\[features\]/,/^\[dependencies\]/p' "$R/argon2-0.6.0/Cargo.toml"

echo
echo "=== argon2 lib.rs pub exports ==="
grep -n "^pub use\|^pub fn\|^pub struct\|^pub mod" "$R/argon2-0.6.0/src/lib.rs" | head -40

echo
echo "=== does SaltString exist anywhere? ==="
grep -rn "SaltString" "$R/argon2-0.6.0/src/" | head -10 || echo "not in argon2"
grep -rln "SaltString" "$R/password-hash-0.6.1/src/" | head -10 || echo "not in password-hash"

echo
echo "=== password-hash lib.rs exports ==="
grep -n "^pub use\|^pub struct\|^pub fn\|^pub mod" "$R/password-hash-0.6.1/src/lib.rs" | head -40

echo
echo "=== PasswordHash verify API ==="
grep -rn "fn verify_password\|impl PasswordHash\|pub struct PasswordHash" "$R/password-hash-0.6.1/src/" | head -20
