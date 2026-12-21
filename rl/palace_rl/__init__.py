"""Python access to the Palace RL environment (Rust engine via PyO3).

Build the extension first: ``nix develop .#rl -c rl/build.sh``.
"""
from dataclasses import dataclass

import numpy as np

from . import _native

OBS_DIM: int = _native.OBS_DIM
ACT_DIM: int = _native.ACT_DIM
SETUP_DIM: int = _native.SETUP_DIM
PRIV_DIM: int = _native.PRIV_DIM
MAX_PLIES: int = _native.MAX_PLIES


@dataclass
class Batch:
    """One decision per environment.

    Legal-action rows for env ``i`` are ``actions[offsets[i]:offsets[i + 1]]``.
    ``privileged`` sees hidden cards: use it only for a training critic.
    """

    obs: np.ndarray         # (n, OBS_DIM) float32
    privileged: np.ndarray  # (n, PRIV_DIM) float32
    actions: np.ndarray     # (total_actions, ACT_DIM) float32
    offsets: np.ndarray     # (n + 1,) int64
    seats: np.ndarray       # (n,) int64
    homes: np.ndarray = None  # (n,) int64: learner's assigned seat (VecEnv only)
    table_choice: np.ndarray = None  # (n,) int64: endgame table's menu index or -1
    table_value: np.ndarray = None   # (n,) float32: table value for the mover, NaN if uncovered

    @property
    def counts(self) -> np.ndarray:
        return np.diff(self.offsets)


@dataclass
class StepResult:
    done: np.ndarray       # (n,) bool: game ended this step (env auto-resets)
    winner: np.ndarray     # (n,) int64: winning seat, -1 draw; valid where done
    truncated: np.ndarray  # (n,) bool: ended by the MAX_PLIES guard
    seat: np.ndarray       # (n,) int64: seat that just acted
    cut: np.ndarray = None        # (n,) bool: ended at an endgame-table position
    cut_seat: np.ndarray = None   # (n,) int64: seat whose value cut_value is
    cut_value: np.ndarray = None  # (n,) float32: table value in [-1, 1] for cut_seat


def _f32(raw: bytes, width: int) -> np.ndarray:
    return np.frombuffer(bytearray(raw), dtype="<f4").reshape(-1, width)


def _batch(obs, priv, acts, offsets, seats, homes=None, table_choice=None, table_value=None) -> Batch:
    return Batch(obs=_f32(obs, OBS_DIM), privileged=_f32(priv, PRIV_DIM),
                 actions=_f32(acts, ACT_DIM),
                 offsets=np.asarray(offsets, dtype=np.int64),
                 seats=np.asarray(seats, dtype=np.int64),
                 homes=None if homes is None else np.asarray(homes, dtype=np.int64),
                 table_choice=np.asarray(table_choice, dtype=np.int64) if table_choice else None,
                 table_value=np.asarray(table_value, dtype=np.float32) if table_value else None)


@dataclass
class ExpertData:
    batch: Batch
    labels: np.ndarray   # (n,) int64: expert's index within each menu
    outcome: np.ndarray  # (n,) float32: +1 win / -1 loss / 0 draw, deciding seat
    games: int


def collect_expert(expert: str = "medium", games: int = 1000, seed: int = 0,
                   explore: float = 0.0, threads: int = 0,
                   cards_per_row: int = 3) -> ExpertData:
    """Record every decision of ``expert`` vs ``expert`` games (in Rust).

    With probability ``explore`` a random legal move is played instead
    (still labelled with the expert's choice) to widen state coverage.
    """
    obs, priv, acts, offsets, seats, labels, outcome, n = _native.collect_expert(
        expert, games, seed, explore, threads, cards_per_row)
    return ExpertData(_batch(obs, priv, acts, offsets, seats),
                      np.asarray(labels, dtype=np.int64),
                      np.frombuffer(bytearray(outcome), dtype="<f4").copy(), n)


class VecEnv:
    """``n`` independent games stepped in parallel in Rust.

    ``opponent`` is ``self`` (the caller chooses for both seats), ``random``,
    ``easy``, ``medium`` or ``hard``. Seats alternate by seed. With
    ``duplicate``, seeds ``2k`` and ``2k + 1`` deal the same cards with the
    learner in opposite seats (for evaluation).
    """

    def __init__(self, n: int, opponent: str = "self", seed: int = 0,
                 threads: int = 0, cards_per_row: int = 3, duplicate: bool = False,
                 tablebase: bool = False, rules: str = "house"):
        if rules == "standard" and tablebase:
            raise ValueError("House table only")
        self.rules = rules
        self._env = _native.VecEnv(n, opponent, seed, threads, cards_per_row, duplicate, rules)
        self.n = n
        if tablebase and not self._env.use_tablebase():
            raise FileNotFoundError("endgame table not found (PALACE_TABLEBASE or target/palace-tablebase)")

    def observe(self) -> Batch:
        return _batch(*self._env.observe())

    def step(self, choices) -> StepResult:
        done, winner, truncated, seat, cut, cut_seat, cut_value = self._env.step([int(c) for c in choices])
        return StepResult(np.asarray(done), np.asarray(winner), np.asarray(truncated), np.asarray(seat),
                          np.asarray(cut), np.asarray(cut_seat), np.asarray(cut_value, dtype=np.float32))

    def set_setup(self, mode: str = "deep", path: str = None, explore: float = 0.5, other: str = None):
        """How each game's home seat picks its face-up row: "deep" (Hard's
        plan), "random", or "net" (a setup network file). The other seat
        always uses deep; "explore" plays the network's row or, with
        probability ``explore``, a random one. ``other``: a setup network
        file for the other seat instead of deep. Re-deals every slot."""
        if self.rules == "standard":
            raise ValueError("Standard uses fixed opening setup")
        self._env.set_setup(mode, None if path is None else str(path), explore,
                            None if other is None else str(other))

    def setup_records(self) -> np.ndarray:
        """(n, SETUP_DIM) home-seat setup features of each slot's last
        finished game; valid for slots the last step reported done."""
        return _f32(self._env.setup_records(), SETUP_DIM)

    def set_table_cutoff(self, on: bool = True):
        """End games at the first position the endgame table covers, with the
        table's value as the result (training only)."""
        if not self._env.set_table_cutoff(on):
            raise FileNotFoundError("endgame table not found (PALACE_TABLEBASE or target/palace-tablebase)")
