//! Rule sentences that read the same on every layout. Lines about clicking
//! or tapping belong to the layout that draws them.
pub const GOAL: &str = "The first player to get rid of every card wins.";
pub const BEAT_TOP: &str = "Match or beat the pile’s top rank. Aces rank highest.";
pub const CLEARS: &str = "Twos reset. Tens and four equal ranks clear the pile.";
pub const ZONES: &str = "Play your hand, then your face-up cards, then hidden cards.";
pub const NO_MOVE: &str = "With no legal move, draw blind or take the pile.";
pub const BLIND_FAILS: &str = "If a blind card cannot be played, take the pile.";
pub const LAST_CARD: &str = "No finish on 2, 10 or ace. A final blind one fails.";
pub const REPETITION: &str = "Empty stock: the same position three times is a draw.";
