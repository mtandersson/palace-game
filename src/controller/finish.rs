//! Opt-in player takeover. Policies receive only the acting observation. A
//! decision and its staged marks are discarded whenever control returns.
use super::{seed, Table};
#[cfg(not(target_arch = "wasm32"))]
use palace::bot::Bot;
use palace::bot::{Action, Observation};
use palace::hard_bot::PlayerBot;
#[cfg(target_arch = "wasm32")]
use palace::hard_bot::PlayerDecision;
use palace::{DealSize, RuleSet};

#[cfg(not(target_arch = "wasm32"))]
struct Pending {
    session: u64,
    view: Observation,
    result: std::sync::mpsc::Receiver<(PlayerBot, Option<Action>)>,
}
#[cfg(target_arch = "wasm32")]
struct Pending {
    view: Observation,
    decision: PlayerDecision,
}

#[derive(Default)]
pub(super) struct Finish {
    pub(super) active: bool,
    ready: Option<f64>,
    label: Option<&'static str>,
    session: u64,
    policy: Option<PlayerBot>,
    pending: Option<Pending>,
    proposed: Option<(Observation, Action, f64)>,
}

impl Finish {
    pub(super) fn button_label(&self) -> &'static str {
        if !self.active {
            return "Finish the game for me";
        }
        match self.label {
            Some("Neural") => "Stop · Neural",
            Some("Hard (Neural)") => "Stop · Hard (Neural)",
            Some("Hard") => "Stop · Hard",
            Some("Medium") => "Stop · Medium",
            Some("Easy") => "Stop · Easy",
            _ => "Stop · Choosing…",
        }
    }

    fn start(&mut self) {
        self.active = true;
        self.session = self.session.wrapping_add(1);
        self.label = None;
        self.ready = None;
    }

    fn stop(&mut self) {
        self.active = false;
        self.session = self.session.wrapping_add(1);
        self.ready = None;
        self.label = None;
        self.proposed = None;
        self.policy = None;
        // Discard cooperative computation immediately. On native a running
        // worker may finish its bounded search, but cannot apply a move. Keep
        // the receiver until it returns, so rapid Stop/Start cannot fan out
        // threads or reuse its policy/results in the new session.
        #[cfg(target_arch = "wasm32")]
        {
            self.pending = None;
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn request(&mut self, view: Observation, rules: RuleSet, size: DealSize) {
        let saved = self.policy.take();
        let (send, result) = std::sync::mpsc::sync_channel(1);
        let observe = view.clone();
        let rng = seed();
        let spawned = std::thread::Builder::new().name("palace-player-takeover".into()).spawn(move || {
            let mut bot = saved.unwrap_or_else(|| PlayerBot::new(rules, size, rng));
            let action = bot.choose(&observe);
            let _ = send.send((bot, action));
        });
        // A failed spawn disconnects the channel; poll stops safely.
        drop(spawned);
        self.pending = Some(Pending { session: self.session, view, result });
    }

    #[cfg(target_arch = "wasm32")]
    fn request(&mut self, view: Observation, rules: RuleSet, size: DealSize) {
        let policy = self.policy.get_or_insert_with(|| PlayerBot::new(rules, size, seed()));
        self.label = Some(policy.label());
        let decision = policy.begin(&view);
        self.pending = Some(Pending { view, decision });
    }

    /// Some((observation, action)) is a completed decision for this session.
    /// A disconnected worker returns no action and the client stops safely.
    #[cfg(not(target_arch = "wasm32"))]
    fn poll(&mut self) -> Option<(Observation, Option<Action>)> {
        use std::sync::mpsc::TryRecvError;
        let pending = self.pending.as_ref()?;
        let result = match pending.result.try_recv() {
            Ok(value) => Some(value),
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => None,
        };
        let pending = self.pending.take().unwrap();
        if pending.session != self.session || !self.active {
            return None;
        }
        let action = result.and_then(|(bot, action)| {
            self.label = Some(bot.label());
            self.policy = Some(bot);
            action
        });
        Some((pending.view, action))
    }

    #[cfg(target_arch = "wasm32")]
    fn poll(&mut self) -> Option<(Observation, Option<Action>)> {
        let pending = self.pending.as_mut()?;
        // The network scores each action independently. Yield to rendering
        // and input every four actions, even on a large House hand.
        let result = self.policy.as_mut()?.step(&pending.view, &mut pending.decision, 4)?;
        Some((self.pending.take().unwrap().view, result))
    }
}

impl Table {
    pub(super) fn finish_available(&self) -> bool {
        !self.game.setup && !self.game.is_finished() && self.new_game.is_none()
    }

    pub(super) fn toggle_finish(&mut self) {
        if self.finish.active {
            self.stop_finish();
            self.message = "Stopped. You are playing again.".into();
        } else if self.finish_available() {
            self.selected.clear();
            self.play_grab = None;
            self.keyboard_nav = false;
            // Stop returns the player to manual control, not a lingering
            // forced-move autoplay setting.
            self.autoplay = false;
            self.autoplay_at = None;
            self.finish.start();
            self.message = "The computer will finish the game for you. Stop anytime.".into();
        }
    }

    pub(super) fn stop_finish(&mut self) {
        if self.finish.active {
            self.finish.stop();
            self.autoplay = false;
            self.autoplay_at = None;
            self.selected.clear();
            self.play_grab = None;
        }
    }

    pub(super) fn update_finish(&mut self, now: f64) {
        if !self.finish.active {
            // Drain a completed cancelled native worker without retaining its
            // policy or result until the next takeover.
            let _ = self.finish.poll();
            return;
        }
        if !self.finish_available() {
            self.stop_finish();
            return;
        }
        if self.game.turn != 0 || self.in_motion(now) || self.help || self.sheet.is_some() {
            self.finish.ready = None;
            return;
        }
        if let Some((view, action, at)) = self.finish.proposed.take() {
            if now < at {
                self.finish.proposed = Some((view, action, at));
                return;
            }
            // Validate again after visibly marking the move. No worker gets
            // the Game or an opportunity to mutate it; use normal input paths.
            if view != self.game.observation() || !view.legal_actions.contains(&action) {
                self.stop_finish();
                self.message = "Player takeover stopped: the position changed.".into();
                return;
            }
            self.finish.ready = None;
            match action {
                Action::Play { slots, .. } => {
                    self.selected = slots;
                    self.play(None, now);
                }
                Action::RevealBlind { slot } => {
                    self.selected.clear();
                    self.play(Some(slot), now);
                }
                Action::PickUp => {
                    self.selected.clear();
                    self.pickup(now);
                }
                Action::Gamble | Action::Pass => {
                    self.selected.clear();
                    self.play(None, now);
                }
            }
            if self.game.is_finished() {
                self.stop_finish();
            }
            return;
        }
        if let Some((view, action)) = self.finish.poll() {
            let Some(action) = action.filter(|a| view == self.game.observation() && view.legal_actions.contains(a)) else {
                self.stop_finish();
                self.message = "Player takeover stopped: no legal decision.".into();
                return;
            };
            if let Action::Play { slots, .. } = &action {
                self.selected = slots.clone();
            }
            // Cards are lifted first. The same play method then animates every
            // selected card, pile clear, blind reveal and refill as usual.
            self.finish.proposed = Some((view, action, now + 0.30));
            return;
        }
        if self.finish.pending.is_some() || now < *self.finish.ready.get_or_insert(now + 0.65) {
            return;
        }
        #[cfg(target_arch = "wasm32")]
        if (self.game.rules() == RuleSet::Standard || palace::hard_bot::hard_available(self.game.rules(), self.game.deal_size()))
            && self.game.stock.is_empty()
            && self.game.pile.is_empty()
            && (46..=50).contains(&self.game.discarded_count())
        {
            #[link(wasm_import_module = "env")]
            extern "C" {
                fn table_pending() -> bool;
            }
            self.endgame_score.borrow_mut().points(&self.game.observation());
            // Same async cache preflight as the normal opponent.
            if unsafe { table_pending() } {
                return;
            }
        }
        self.finish.request(self.game.observation(), self.game.rules(), self.game.deal_size());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::controller::Input;
    use crate::{layout, FINISH};
    use macroquad::prelude::vec2;
    use palace::{Card, Rank, Suit};

    fn started() -> Table {
        let mut t = Table::from_seed(0., false, RuleSet::Standard, DealSize::STANDARD, 7);
        t.game.setup = false;
        t.game.turn = 0;
        t.game.stock.clear();
        t.game.players[0].hand = vec![Card::new(Rank::Five, Suit::Clubs), Card::new(Rank::Five, Suit::Hearts)];
        t.bot_prep_skipped = true;
        t.fit_layout(vec2(1000., 720.), false);
        t
    }

    fn click(t: &mut Table, now: f64) {
        t.step(Input { pointer: FINISH.center(), click: true, ..Default::default() }, now);
    }

    #[test]
    fn stop_during_staged_marks_keeps_game_and_existing_animation_path() {
        let mut t = started();
        let before = t.game.observation();
        let action =
            before.legal_actions.iter().find(|action| matches!(action, Action::Play { slots, .. } if slots.len() == 2)).unwrap().clone();
        click(&mut t, 10.);
        assert!(t.finish.active && !t.controls(10.).can_interact);
        t.selected = vec![0, 1];
        t.finish.proposed = Some((before.clone(), action.clone(), 11.));
        click(&mut t, 10.9);
        assert!(!t.finish.active && t.selected.is_empty());
        t.step(Input::default(), 11.5);
        assert_eq!(t.game.observation(), before);
        assert!(t.controls(11.5).can_interact);
        click(&mut t, 12.);
        t.selected = vec![0, 1];
        t.finish.proposed = Some((before, action, 12.3));
        t.step(Input::default(), 12.4);
        assert_eq!(t.game.pile.len(), 2);
        assert!(t.animations.flight.is_some(), "normal grouped play flight");
        click(&mut t, 12.5);
        assert!(!t.finish.active && t.animations.flight.is_some(), "stop does not erase an already committed animation");
    }

    #[test]
    fn stale_worker_result_after_stop_and_restart_is_ignored() {
        let mut t = started();
        click(&mut t, 10.);
        let view = t.game.observation();
        let (send, result) = std::sync::mpsc::sync_channel(1);
        let session = t.finish.session;
        t.finish.pending = Some(Pending { session, view: view.clone(), result });
        click(&mut t, 10.1);
        click(&mut t, 10.2);
        let action = view.legal_actions[0].clone();
        send.send((PlayerBot::new(RuleSet::Standard, DealSize::STANDARD, 1), Some(action)))
            .unwrap_or_else(|_| panic!("receiver retained until old worker returns"));
        assert!(t.finish.poll().is_none());
        assert!(t.finish.pending.is_none() && t.finish.policy.is_none());
        assert_eq!(t.game.observation(), view);
        t.open_new_game(true);
        assert!(!t.finish.active);
        assert!(t.new_game.is_some());
    }

    #[test]
    fn redeal_retains_a_cancelled_worker_until_it_returns() {
        let mut t = started();
        click(&mut t, 10.);
        let old_view = t.game.observation();
        let (send, result) = std::sync::mpsc::sync_channel(1);
        t.finish.pending = Some(Pending { session: t.finish.session, view: old_view.clone(), result });
        t.open_new_game(true);
        t.new_game_input(&Input { confirm: true, ..Default::default() }, 11.);
        assert!(t.game.setup && !t.finish.active && t.finish.pending.is_some());
        t.game.setup = false;
        t.game.turn = 0;
        let fresh = t.game.observation();
        t.toggle_finish();
        assert!(t.finish.pending.is_some(), "do not start another worker during the old decision");
        send.send((PlayerBot::new(RuleSet::Standard, DealSize::STANDARD, 1), old_view.legal_actions.first().cloned()))
            .unwrap_or_else(|_| panic!("old worker receiver must remain"));
        assert!(t.finish.poll().is_none());
        assert_eq!(t.game.observation(), fresh);
        assert!(t.finish.pending.is_none() && t.finish.policy.is_none());
    }

    #[test]
    fn actual_policy_marks_one_legal_move_and_does_not_change_the_opponent() {
        let mut t = started();
        let view = t.game.observation();
        click(&mut t, 10.);
        let until = std::time::Instant::now() + std::time::Duration::from_secs(3);
        let mut now = 10.;
        while t.finish.proposed.is_none() && std::time::Instant::now() < until {
            now += 0.1;
            t.step(Input::default(), now);
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        let (_, action, at) = t.finish.proposed.as_ref().expect("actual learned player decided");
        assert!(view.legal_actions.contains(action));
        assert_eq!(t.finish.button_label(), "Stop · Hard (Neural)");
        assert_eq!(t.game.observation(), view, "marking has not played the move");
        let at = *at;
        t.step(Input::default(), at + 0.01);
        assert_ne!(t.game.observation(), view);
        assert!(t.animations.flight.is_some());
        assert_eq!(t.opponent, super::super::Difficulty::Easy);
    }

    #[test]
    fn takeover_can_finish_the_game_one_legal_animated_move_at_a_time() {
        let mut t = started();
        t.game.players[0].hand = vec![Card::new(Rank::Ten, Suit::Clubs), Card::new(Rank::Five, Suit::Hearts)];
        t.game.players[0].open.clear();
        t.game.players[0].hidden.clear();
        t.game.pile = vec![Card::new(Rank::Nine, Suit::Clubs)];
        click(&mut t, 10.);
        let mut moves = 0;
        let until = std::time::Instant::now() + std::time::Duration::from_secs(3);
        let mut now = 10.;
        let mut previous = t.game.observation();
        while !t.game.is_finished() && std::time::Instant::now() < until {
            now += 0.1;
            t.step(Input::default(), now);
            let view = t.game.observation();
            if view != previous {
                moves += 1;
                assert!(t.animations.flight.is_some());
                previous = view;
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        assert!(t.game.is_finished() && moves == 2 && !t.finish.active);
        assert!(t.controls(now).finish.is_none());
    }

    #[test]
    fn portrait_finish_menu_and_stop_button_work() {
        use super::super::sheet::MenuRow;
        let mut t = started();
        t.fit_layout(vec2(390., 720.), true);
        let p = layout::portrait().unwrap();
        let tap = |t: &mut Table, at, now| t.step(Input { pointer: at, click: true, tap_lifts: true, ..Default::default() }, now);
        tap(&mut t, p.menu().center(), 10.);
        let rows = t.menu_rows();
        let idx = rows.iter().position(|(r, _)| *r == MenuRow::Finish).unwrap();
        tap(&mut t, p.sheet_rows(rows.len())[idx].center(), 10.1);
        assert!(t.finish.active && t.sheet.is_none());
        tap(&mut t, p.primary(false).center(), 10.2);
        assert!(!t.finish.active);
        t.fit_layout(vec2(1000., 720.), false);
    }
}
