# Card Table

Renderer-neutral Rust building blocks for an interactive card table:
ordered deal timelines, animated card rectangles, and stack placement and
picking from the same geometry. The library produces presentation data;
your game supplies rules, artwork, layout policy, and visible faces.
The default build has no dependencies beyond the Rust standard library.

```sh
cargo run --example deal
cargo test --all-targets
cargo test --doc
```

A caller computes destination rectangles and supplies a shared elapsed duration
each frame. Draw the returned rectangles with your existing renderer. Keep card
identities and reveal decisions in the app, indexed however the game needs; do
not key multi-deck cards by rank and suit. For reduced motion, set delays and
durations to zero. On cancellation, stop sampling and draw the game's current
layout. Rectangle coordinates may be pixels or logical units, but endpoints
must use the same units and use finite coordinates/nonnegative sizes.

`Easing` is an unsealed trait so an app can implement its own timing curve without
coupling to a renderer. The headless example demonstrates a curve and a three-card
stagger. Early 0.1 pilot APIs may change as the two app integrations are tested.

## Bringing your own artwork

Keep the atlas and your renderer in the app. At draw time, look up each visual
card's sampled destination rectangle and choose an atlas source rectangle:
a back region for a hidden card, or the appropriate face region only if the
player is allowed to see the face. Represent those cases separately in the view
(e.g. `Back` and `Front(FaceKey)`); do not attach the hidden face key to a back.
Use opaque per-view instance IDs, including for duplicate cards, and avoid
stable identity links across visibility boundaries where they would reveal
information. The core does not load or draw artwork. The optional Macroquad painter accepts
explicit face and back sets, handles lookups and uploads, and never decides
which face a player is allowed to see.

For built-in timing try `SmoothStep` or `EaseOutCubic` with `sample_with`.
Curves can change timing but cannot overshoot either geometry endpoint.

## Deal choreography

Construct `Deal::staggered` from the stock rectangle and an ordered sequence
of `DealTarget { key, destination }` values. Give each physical card its own
opaque key; the deal does not know rank, suit, rules, or visibility. Draw
`InFlight` cards over the board, let `Waiting` cards share the stock position,
and use `Arrived` to decide when to hand off to the normal board renderer.
The timeline does not mutate game state. Reject duplicate targets, invalid
rectangles and timing overflow before rendering.


## Stack layout and input
Use `Pile::fan(base, (dx, dy), count)` to place a stack from bottom to top.
Draw the slots from `pile.slots(clip)`, using `slot.rect` to position the
whole card and `slot.visible` as its clip, not as a resized card. Pass the
same clip to `pile.hit_test(pointer, clip)` for the topmost visible slot.
An application's input handlers still decide whether that card may move.
Use stack layer counts for a stylized source deck, or one slot per card
for a selectable overlapping tableau.

Opening layouts and ownership of card faces remain application concerns.
Neither the deal nor the pile requires a display or knows which game is
running. The API remains experimental until desktop pilots are validated.

## Optional GPU rendering and decks

Enable the `macroquad` feature for `card_table::render::CardRenderer`. Supply your own atlas or choose built-in fronts and backs from `card_table::assets`. Neither the renderer nor the default build embeds artwork. The host owns the event loop, rules and reveal decisions. Use `replace_faces` or `replace_back` to change one side independently.


This vendored snapshot intentionally contains only the two components used by Palace. Neither is included by default. Choose `classic-faces`, `crown-back`, or both with the `palace-deck` feature. The upstream catalog can grow without adding artwork to this distribution. Both asset descriptors use the same public types as the full catalog. See [provenance](assets/PROVENANCE.md).
