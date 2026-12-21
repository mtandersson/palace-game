"""Sanity checks for the Standard Python/Rust boundary."""
from palace_rl import VecEnv

for options in ({"cards_per_row": 4}, {"opponent": "medium"}, {"tablebase": True}):
    try:
        VecEnv(2, rules="standard", **options)
    except ValueError:
        continue
    raise AssertionError(options)

for opponent in ("self", "easy"):
    env = VecEnv(8, opponent, duplicate=True, rules="standard")
    assert (env.observe().obs[:, -2] == 0).all()
    for _ in range(128):
        env.step([0] * 8)
    assert (env.observe().obs[:, -2] == 0).all()
assert (VecEnv(8).observe().obs[:, -2] == 1).all()
