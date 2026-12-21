# Card-table motion pilot

This test branch uses a source snapshot of the independent MIT-licensed
`card-table` crate at commit `7c55be50cee209366558a088ee0f0e6570309976`. The temporary
snapshot in `vendor/card-table` keeps the branch buildable from a single
checkout, without credentials for a second repository. Make changes to the
standalone crate first; replace this snapshot with a pinned external dependency
once its distribution path is settled.

The crate owns the ordered opening timeline, stagger, flight geometry and
pile stack geometry. The game still owns allowed faces, flip choreography,
table policy, input locks and game rules. The core crate stays graphics-free; the separate renderer package
ships the shared card artwork and Macroquad adapter. Games can use its clipping and picking APIs for future
pile UI without switching away from Macroquad.

The library demonstrates a downstream `Easing` implementation:
`cargo run --manifest-path vendor/card-table/Cargo.toml --locked --example deal`.

Run the desktop game with `cargo run --locked --release --bin palace`.
Start a new game and watch cards leave the shrinking stock pile and land in
seat order. The real stock is unchanged.

## Shared card rendering
The desktop pilot uses the shared GPU painter and standard deck by default.
Add `-- --palace-back` to the launch command to restore the branded crown
back, or `-- --palace-fronts` to choose Palace's original face atlas.
The two options are independent. Palace still owns which faces may be
shown, flip timing, controls and table layout.
