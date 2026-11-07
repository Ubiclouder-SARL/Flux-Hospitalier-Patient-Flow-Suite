#!/bin/sh
R=/usr/local/cargo/registry/src/index.crates.io-1949cf8c6b5b557f

echo "=== argon2 lib.rs: all pub items ==="
grep -n "pub " "$R/argon2-0.6.0/src/lib.rs" | head -40

echo
echo "=== argon2: is PasswordHash re-exported? ==="
grep -rn "PasswordHash" "$R/argon2-0.6.0/src/lib.rs" | head -10

echo
echo "=== argon2 PasswordHasher/Verifier impls ==="
grep -rn "impl PasswordHasher\|impl PasswordVerifier\|PasswordVerifier for" "$R/argon2-0.6.0/src/" | head -10

echo
echo "=== getrandom versions present in registry ==="
ls "$R" | grep -E '^getrandom' || echo none

echo
echo "=== getrandom 0.3 top-level API ==="
grep -n "^pub fn fill\|^pub fn fill_bytes\|pub use" "$R"/getrandom-0.3*/src/lib.rs 2>/dev/null | head -20

echo
echo "=== password-hash re-export of rand_core / getrandom helpers ==="
grep -rn "pub use\|pub mod" "$R/password-hash-0.6.1/src/lib.rs" | head -30
