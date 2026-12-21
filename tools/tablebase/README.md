# Generate the Palace endgame table locally

From the repository root on Linux with Nix:

```sh
nix develop -c cargo run --release --no-default-features \
  --features observer-zstd --bin palace-tablebase
```

With a working Rust toolchain and C compiler, run the same command without
the `nix develop -c` prefix. Cargo builds Zstd from source. To skip packing,
replace `observer-zstd` with `observer-tables`.

By default the generator uses Rust's count of the logical CPUs available to
the process (including any CPU affinity limits). Give it fewer if you want to
use the computer for other things:

```sh
nix develop -c cargo run --release --no-default-features \
  --features observer-zstd --bin palace-tablebase -- --jobs 8 --out target/tablebase
```

The computation is parallel; the final merge and verification are single
passes. This is a long, CPU-intensive job. Allow at least 3 GB of free disk
space for intermediate layers and final files, plus space for Cargo's build.
Allow several GB of RAM for packing. If interrupted, repeat the same command
with the same output directory. Finished, valid checkpoints are reused; the
number of workers may change. Don't run two generators on the same directory.
Use a fresh output directory when changing the generator or the underlying
model. The default destination is `target/palace-tablebase`.

For a short run that exercises generation, merge, and packing on samples
from each layer without creating a real table, append `-- --smoke` to the
first command. Sample output is isolated in a `smoke/` subdirectory.

The full run writes `palace-through-six-with-actions.bin` (about 624 MB) and,
with Zstd enabled, `palace-through-six-with-actions.packed` (about 127 MB with
the tested Zstd version). Both retain expected points and a recommended move.
The packed file uses independently decompressible blocks. All packed keys,
points and moves are read back and compared with the raw file. Compressed
bytes can vary with the installed Zstd implementation. The raw reference
contained 52,003,564 distinct positions.

Scope: two-player House games with three or four starting cards per row, two
to six live cards, empty stock and a just-cleared pile, under the documented
observer model and continuation policy. Not perfect play for arbitrary
positions. Hard reads the packed table on demand at the default output path. Set
`PALACE_TABLEBASE` to use a packed file from a different location. The raw
file is the input to the pack command. Keep generated data out of Git.

## Standard

Generate a separate Standard table using all available CPUs.

```sh
nix develop -c cargo run --release --no-default-features \
  --features observer-zstd --bin palace-tablebase -- --standard
```

Put `--standard` first. The output lives under `target/palace-tablebase/standard/`.
The packed file is `standard-through-six.packed`. The loader checks a separate
file signature for both raw and compressed data. House clients cannot use it.
Standard Neural opens the generated file automatically at this location.

Counts refer to live cards across both seats. One is already terminal. For
each count from two through six the generator validates and merges the
closed and applicable face-up positions, then makes those actions available
to every worker computing larger positions. A later clear consults a smaller
table when covered. Otherwise play uses the existing fixed continuation.
Only the action is reused, so each simulated world still resolves against
its actual cards. A third visit to the same position scores one point out of two.
The same score applies to branches still unresolved at 1,000 plies.

The Standard model starts with three cards per row and allows finishing
on any rank. It excludes House straights and voluntary pickups. As with the
House table, the root must have an empty stock and just-cleared pile.
The table declines positions where a prior blocked hand rules out any
remaining unknown rank in an unknown opposing hand. Such public evidence
cannot be represented by the current key. These are policy estimates.
