#!/bin/sh
R=/usr/local/cargo/registry/src/index.crates.io-1949cf8c6b5b557f

echo "=== argon2 Params::new ==="
grep -n -A12 "impl Params" "$R/argon2-0.6.0/src/params.rs" | head -30
grep -n "pub const fn new\|pub fn new" "$R/argon2-0.6.0/src/params.rs" | head -10

echo
echo "=== getrandom 0.4 public fns ==="
grep -n "^pub fn \|^pub use " "$R/getrandom-0.4.3/src/lib.rs" | head -20

echo
echo "=== getrandom 0.4 fill signature ==="
grep -n -A6 "pub fn fill" "$R/getrandom-0.4.3/src/lib.rs" | head -20
