# card-table-macroquad

GPU-backed card drawing for an existing Macroquad window: atlas caching,
card surfaces, flipped widths, selection, clipping and a built-in CC0
deck. The game holds the render-thread cache across frames; it retains
the camera, layout, input and rules. Send only `Back` or an authorized
`Front`; card IDs and hidden identities do not belong in render data.

Use `CardRenderer::standard()` in the active window or supply faces and
backs independently with `CardRenderer::with_art`. Give the renderer an
explicit mapping of every face to its atlas region (A–K in spades, hearts,
clubs, diamonds) instead of relying on the game's internal order. Either
side can fall back to the standard deck. Customize the palette without
reloading textures. See the [deck provenance](assets/README.md).

`cargo run -p card-table-macroquad --example standard` opens the sample.
`cargo test -p card-table-macroquad` checks atlas decoding and geometry
without a window. The root card-table crate remains graphics-free.
