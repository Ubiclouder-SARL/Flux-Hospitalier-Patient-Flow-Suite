#!/bin/sh
# Inspect the argon2 / password-hash API so the server code matches reality.
set -e
R=$(ls -d /usr/local/cargo/registry/src/*/ 2>/dev/null | head -1)
echo "registry src: $R"
ls "$R" | grep -E 'argon2|password-hash' || echo "(none found)"

echo
echo "=== password-hash: PasswordHasher trait ==="
sed -n '/pub trait PasswordHasher/,/^}/p' "$R/password-hash-0.6.1/src/lib.rs" 2>/dev/null || echo "lib.rs not found"

echo
echo "=== password-hash: SaltString / generate ==="
grep -rn "pub struct SaltString\|pub fn generate\|pub fn encode_small" "$R/password-hash-0.6.1/src/salt.rs" 2>/dev/null | head -20

echo
echo "=== password-hash features ==="
sed -n '/^\[features\]/,/^\[\[/p' "$R/password-hash-0.6.1/Cargo.toml"

echo
echo "=== argon2 features ==="
sed -n '/^\[features\]/,/^\[target/p' "$R/argon2-0.6.0/Cargo.toml"

echo
echo "=== argon2 public exports ==="
grep -n "^pub use\|^pub fn\|^pub struct" "$R/argon2-0.6.0/src/lib.rs" | head -30
