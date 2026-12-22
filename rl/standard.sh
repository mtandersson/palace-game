#!/usr/bin/env bash
# Run in nix develop .#rl-rocm from the repository root.
set -euo pipefail
python -c 'import torch; print(torch.cuda.get_device_name())'
rl/build.sh
python rl/standard_smoke.py
cargo build --release --no-default-features --features zstd --bin palace-rl-bench
python -u rl/standard.py "$@"
if [[ -f assets/neural/standard.palnet ]]; then
    cargo test --release --all-features standard_neural
fi
