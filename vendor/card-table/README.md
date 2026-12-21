# Card Table

Small Rust library for laying out motion between card rectangles, independent of
the game engine and renderer. This pilot focuses on sampling a single flight and
staggering a group of flights with per-card delays. No game rules, card artwork,
graphics dependencies, timers, or hidden identities are included.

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
information. The current library neither loads artwork nor draws it. A future
atlas or renderer adapter can automate these lookups without changing game
rules or owning face visibility.

For built-in timing try `SmoothStep` or `EaseOutCubic` with `sample_with`.
Curves can change timing but cannot overshoot either geometry endpoint.
