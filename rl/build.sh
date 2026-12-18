#!/usr/bin/env bash
# Build the palace_rl native extension and place it next to the Python
# package. Run inside the RL dev shell: nix develop .#rl -c rl/build.sh
set -euo pipefail
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
cargo build --release --manifest-path "$here/palace-py/Cargo.toml"
# Replace atomically (new inode): running trainers keep the old mapping.
cp -f "$here/palace-py/target/release/lib_native.so" "$here/palace_rl/_native.so.new"
mv -f "$here/palace_rl/_native.so.new" "$here/palace_rl/_native.so"
echo "built $here/palace_rl/_native.so"
