# Card-table motion pilot

This test branch uses a source snapshot of the independent MIT-licensed
`card-table` crate at commit `2f3f53ca63c76129066754aba4b40998ea8c721d`. The temporary
snapshot in `vendor/card-table` keeps the branch buildable from a single
checkout, without credentials for a second repository. Make changes to the
standalone crate first; replace this snapshot with a pinned external dependency
once its distribution path is settled.

The crate handles time, easing and rectangle interpolation. The game still owns
which card is drawn, which face is visible, the flip animation, layout, rules
and saved state. No art is shipped by the crate. This is a motion pilot, not
a GPU renderer replacement.

The library demonstrates a downstream `Easing` implementation:
`cargo run --manifest-path vendor/card-table/Cargo.toml --locked --example deal`.

Run the desktop game with `cargo run --locked --release --bin palace`.
Start a new game and watch the opening deal.
