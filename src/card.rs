//! Valid card identities shared by the rules, observers, policies and desktop.
use std::fmt;

/// Standard Palace ordering. Numeric codes remain compatible with the original
/// engine and asset manifest: 2–14, with ace high.
#[repr(u8)]
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum Rank {
    Two = 2,
    Three,
    Four,
    Five,
    Six,
    Seven,
    Eight,
    Nine,
    Ten,
    Jack,
    Queen,
    King,
    Ace,
}

impl Rank {
    pub const COUNT: usize = 13;
    pub const ALL: [Self; Self::COUNT] = [
        Self::Two,
        Self::Three,
        Self::Four,
        Self::Five,
        Self::Six,
        Self::Seven,
        Self::Eight,
        Self::Nine,
        Self::Ten,
        Self::Jack,
        Self::Queen,
        Self::King,
        Self::Ace,
    ];

    /// Zero-based index in rank-indexed arrays and masks, in ascending order.
    pub const fn index(self) -> usize {
        (self as usize) - (Self::Two as usize)
    }

    /// The next nominal rank, or no successor for ace. Rules can still exclude
    /// individual ranks (a ten, for example, cannot occur in a House straight).
    pub fn successor(self) -> Option<Self> {
        Self::ALL.get(self.index() + 1).copied()
    }

    pub(crate) fn through(self, last: Self) -> impl ExactSizeIterator<Item = Self> {
        let ranks: &'static [Self] = &Self::ALL;
        ranks.get(self.index()..last.index() + 1).unwrap_or_default().iter().copied()
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Two => "2",
            Self::Three => "3",
            Self::Four => "4",
            Self::Five => "5",
            Self::Six => "6",
            Self::Seven => "7",
            Self::Eight => "8",
            Self::Nine => "9",
            Self::Ten => "10",
            Self::Jack => "J",
            Self::Queen => "Q",
            Self::King => "K",
            Self::Ace => "A",
        }
    }
}

/// Stable suit order for the shuffle's initial deck and the desktop atlases:
/// spades, hearts, clubs, diamonds. Suit never affects play legality.
#[repr(u8)]
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum Suit {
    Spades = 0,
    Hearts,
    Clubs,
    Diamonds,
}

impl Suit {
    pub const ALL: [Self; 4] = [Self::Spades, Self::Hearts, Self::Clubs, Self::Diamonds];

    /// Zero-based index in suit-indexed arrays, in stable deck/atlas order.
    pub const fn index(self) -> usize {
        self as usize
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Spades => "spades",
            Self::Hearts => "hearts",
            Self::Clubs => "clubs",
            Self::Diamonds => "diamonds",
        }
    }
}

/// Invalid raw code at an import or asset boundary, not a game state.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CardCodeError {
    Rank(u8),
    Suit(u8),
}

impl fmt::Display for CardCodeError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Rank(code) => write!(out, "invalid rank code {code}; expected 2 through 14"),
            Self::Suit(code) => write!(out, "invalid suit code {code}; expected 0 through 3"),
        }
    }
}

impl std::error::Error for CardCodeError {}

impl TryFrom<u8> for Rank {
    type Error = CardCodeError;

    fn try_from(code: u8) -> Result<Self, Self::Error> {
        code.checked_sub(Self::Two.into()).and_then(|i| Self::ALL.get(usize::from(i)).copied()).ok_or(CardCodeError::Rank(code))
    }
}

impl TryFrom<u8> for Suit {
    type Error = CardCodeError;

    fn try_from(code: u8) -> Result<Self, Self::Error> {
        Self::ALL.get(usize::from(code)).copied().ok_or(CardCodeError::Suit(code))
    }
}

impl From<Rank> for u8 {
    fn from(rank: Rank) -> Self {
        rank as Self
    }
}

impl From<Suit> for u8 {
    fn from(suit: Suit) -> Self {
        suit as Self
    }
}

impl fmt::Display for Rank {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str(self.label())
    }
}

impl fmt::Display for Suit {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str(self.label())
    }
}

/// A physical card. A card back has no identity and is represented separately
/// as `None` by observers that are not entitled to see the face.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct Card {
    pub rank: Rank,
    pub suit: Suit,
}

impl Card {
    pub const DECK_SIZE: usize = Rank::COUNT * Suit::ALL.len();

    pub const fn new(rank: Rank, suit: Suit) -> Self {
        Self { rank, suit }
    }

    /// The canonical unshuffled deck, suit-major for seeded compatibility.
    pub fn deck() -> impl Iterator<Item = Self> {
        Suit::ALL.into_iter().flat_map(|suit| Rank::ALL.map(|rank| Self::new(rank, suit)))
    }

    /// Zero-based physical identity in canonical deck order.
    pub const fn deck_index(self) -> usize {
        self.suit.index() * Rank::COUNT + self.rank.index()
    }
}

impl TryFrom<(u8, u8)> for Card {
    type Error = CardCodeError;

    fn try_from((rank, suit): (u8, u8)) -> Result<Self, Self::Error> {
        Ok(Self::new(rank.try_into()?, suit.try_into()?))
    }
}

impl fmt::Display for Card {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(out, "{} of {}", self.rank, self.suit)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn stable_deck_indices_and_all_raw_codes_round_trip() {
        let deck: Vec<_> = Card::deck().collect();
        assert_eq!(deck.len(), 52);
        assert_eq!(deck.iter().collect::<HashSet<_>>().len(), Card::DECK_SIZE);
        for (i, &card) in deck.iter().enumerate() {
            assert_eq!(card.deck_index(), i);
            let codes = (2 + (i % 13) as u8, (i / 13) as u8);
            assert_eq!(Card::try_from(codes), Ok(card));
            assert_eq!((u8::from(card.rank), u8::from(card.suit)), codes);
        }
        for code in u8::MIN..=u8::MAX {
            assert_eq!(Rank::try_from(code).is_ok(), (2..=14).contains(&code));
            assert_eq!(Suit::try_from(code).is_ok(), code < 4);
        }
        assert_eq!(Card::try_from((0, 0)), Err(CardCodeError::Rank(0)));
        assert_eq!(Card::try_from((10, 4)), Err(CardCodeError::Suit(4)));
    }

    #[test]
    fn rank_order_and_successor_do_not_wrap() {
        for pair in Rank::ALL.windows(2) {
            assert!(pair[0] < pair[1]);
            assert_eq!(pair[0].successor(), Some(pair[1]));
        }
        assert_eq!(Rank::Ace.successor(), None);
        assert_eq!(Rank::Jack.through(Rank::Ace).collect::<Vec<_>>(), [Rank::Jack, Rank::Queen, Rank::King, Rank::Ace]);
        assert_eq!(Rank::Ace.through(Rank::King).len(), 0);
        assert_eq!(Card::new(Rank::Jack, Suit::Hearts).to_string(), "J of hearts");
    }
}
