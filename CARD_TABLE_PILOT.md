# Card-table motion pilot

This test branch uses a source snapshot of the independent MIT-licensed
`card-table` crate at library commit `d877c5cfea3476de8bcebe67b743f6cc8e975dab`. The temporary
snapshot in `vendor/card-table` keeps the branch buildable from a single
checkout, without credentials for a second repository. Make changes to the
standalone crate first; replace this snapshot with a pinned external dependency
once its distribution path is settled.

The crate owns the ordered opening timeline, stagger, flight geometry and
pile stack geometry. The game still owns allowed faces, flip choreography,
table policy, input locks and game rules. The core crate stays graphics-free; the separate Macroquad renderer ships no artwork. The optional card-table-assets catalog supplies only the selected packs. Games can use its clipping and picking APIs for future
pile UI without switching away from Macroquad.

The library demonstrates a downstream `Easing` implementation:
`cargo run --manifest-path vendor/card-table/Cargo.toml --locked --example deal`.

Run the desktop game with `cargo run --locked --release --bin palace`.
Start a new game and watch cards leave the shrinking stock pile and land in
seat order. The real stock is unchanged.

## Shared card rendering
Palace selects only Classic faces and the Palace crown back. No alternate faces, neutral back or mixed 53-slot PNG atlas is embedded. The historical source files under `assets/deck/` remain available to regenerate the art; they are not embedded. No runtime artwork flags are needed. Palace still owns which faces may be shown, flip timing, controls and table layout.
