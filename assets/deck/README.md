# Palace · Classic deck

These are Adrian Kennard's [CC0 playing cards](https://www.me.uk/cards/),
based on the traditional Goodall & Son courts. The unmodified SVGs in
`originals.zip` are the 52 faces and B-1 from
[Letele Motebang's CC0 distribution](https://github.com/letele/playing-cards/tree/865a78eb940c1232e4b21523577c8fca52f694fe/assets).
See the accompanying `LICENSE` (CC0 1.0). No component code or fonts from that
project are needed. Palace's artwork adaptations are also dedicated under CC0.

The renderer enlarges the original indices, rebalances the field and the
colours, uses the spade device without the print QR/text, and adds a navy,
teal and gold double crown to a larger repeat of the B-1 diamond lattice.
The game draws its own paper, inset edge, selection glow and affordances.
Unknown cards all use one shared back, including in card-counting mode.

## Rebuilding the atlases (optional)

From this directory, run `python3 render.py` with Inkscape 1.4 and Pillow
13.0.0. The input archive contains only SVGs, no scripts; the build is
offline. The two historical PNGs are retained here as regeneration inputs. On the shared-renderer pilot, the game embeds only the separate Classic face PNGs and Palace crown PNGs in the vendored card-table-assets crate; see [the pilot notes](../../CARD_TABLE_PILOT.md). Players
do not need these tools, external files, fonts or an internet connection.
Run `cargo test --release --bin palace` to check the packaged art.

The atlas order is 2 through ace in spades, hearts, clubs, diamonds, then
the back. The script checks the original SVG face metadata against the slot.
Each tile has two pixels of transparent padding on each edge. At normal
desktop scales the game uses the prefiltered 70×98 set; larger/high-DPI
windows use 200×280. Both sheets are under 2048 pixels per side. These original whole-deck PNGs are not embedded on this branch. No SVG parser, runtime
texture generation or per-frame file access is involved.

Input SHA-256: `d86df430f207626d45255652a10e90e1a12ebca6fd27edf6a37064fe8b47d18a`.
