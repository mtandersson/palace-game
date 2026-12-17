# Palace bot interface

Implement `palace::bot::Bot` to replace the built-in policy. This is a local,
synchronous Rust interface. It does not load dynamic libraries, contact
servers, run training, or change the game rules.

```rust
use palace::{bot::{Action, Bot, Observation}, Game};

struct FirstLegal;

impl Bot for FirstLegal {
    fn choose(&mut self, view: &Observation) -> Option<Action> {
        view.legal_actions.first().cloned()
    }
}

let mut game = Game::new(42);
game.start();
let mut policy = FirstLegal;
let chosen = game.bot_turn_with(&mut policy)?;
# Ok::<(), palace::bot::BotTurnError>(())
```

In the desktop app the existing `game.bot_turn()` still runs the ordinary
heuristic. It keeps high cards and specials for later by playing the lowest
legal rank with as many cards of that rank as possible. It chooses to gamble
before picking up, and chooses a blind slot uniformly. Custom policies may
retain state between their own decisions. Use separate policy instances per
seat or game when that state should not be shared.

## What a policy receives

- Current seat, phase and rule preset (`Observation.rules`), winner when
  finished, and the acting seat's hand.
- Both face-up tables, the number of cards in each hand and under each
  table, the stock count, public pile and discarded count.
- At most 64 public events, oldest retained event first: known plays, a
  revealed stock/blind card and whether it was accepted, public pile pickups
  and clear reasons. Refill draws and hidden slot IDs are not logged.
- The engine's complete canonical play menu, including every distinct set of
  one to four equal-ranked cards it would accept, the available blind
  positions, and the gamble and pickup options when permitted. In setup,
  `game.set_rules(palace::RuleSet::House)` enables voluntary pickup and
  stock gambles alongside regular plays. The default policy continues
  to prefer legal card plays, but keeps its last ordinary finisher in
  House when another legal card can be played instead.
  House filters forbidden finishes (twos,
  tens and aces), not blind actions: a forced last blind reveal can fail
  and return the pile. If no card is legal and there is no pile to take,
  `Action::Pass` is the only choice. Once all 40 ordinary cards have
  been cleared without a winner, `Phase::Finished` with no winner
  indicates a draw (`Game::is_draw()`).
- House straights use `Action::Play` with slots in increasing *index* order.
  The menu uses the first matching slot per rank for each legal run:
  at most 24 runs even in a full deck, not 116,736 suit permutations.
  Other legal suit choices are also accepted by the engine. Card identities
  are preserved in public events and sorted by rank for the pile. To validate
  any exact visible selection or determine its last card, the trusted client
  uses `Game::selected_top`.

Policies do not receive opponent hand identities, concealed table cards,
draw order, RNG state or a reference to the game. A blind slot identifies
only the position the player can choose to turn over. An accepted or
failed reveal is then public. Earlier public plays or pickups can naturally
allow deductions about private cards.

## Validation and lifetime

Setup remains the existing manual swap / automatic default setup and is
not a bot choice. A setup or finished observation has no legal actions.
During play, return one action from the current observation. Each visible
selection contains strictly increasing indices. These indices are local to
that decision; do not cache an action and apply it against a different
observation.

`Game::bot_turn_with` asks the policy and validates its response without
yielding the engine to it. An invalid action or no decision returns an error
without changing the game, consuming a draw, or fabricating a fallback move.
Policy code can use `Game::apply_action` only from a trusted caller; ordinary
policy implementations should not receive `Game`. The UI continues to use
the public core API without changing its existing visuals or controls.

Run the headless checks with `cargo test --no-default-features --lib`.

## Card counting

`Observation.card_knowledge` is the same `Game::card_knowledge(seat)`
projection used by the human's optional Card counting display. It contains
known opposing hand membership (not positions), the cleared cards, current
pile, remaining unseen identities, and modelled per-identity odds for an
unknown slot. Only Standard pickups and stock gambles exclude ranks when the
prior hand could not play. In House, neither action proves a blocked hand. A private refill retains proven ownership but relaxes
rank exclusions. Estimates do not model strategic preferences. The Standard
heuristic still chooses exactly as before; custom bots can read this field.
