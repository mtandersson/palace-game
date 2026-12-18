"""Export a policy checkpoint for the desktop app's Neural opponent.

Usage: python rl/export.py [--half] [CHECKPOINT] [OUT]
       (defaults: rl/runs/best.pt -> rl/runs/best.palnet)

--half writes b"PALNET2\\0" with f16 tensors (half the size); the app ships
that file as assets/neural/palace.palnet.

Format (little-endian): b"PALNET1\\0", u32 hidden, u32 layers, u32 obs_dim,
u32 act_dim, then f32 tensors in this order: state layers (weight [out,in],
bias), action layers, action_out (weight [hidden+1, hidden], bias). The
value head is not exported: the app only chooses moves.
"""
import struct
import sys

import numpy as np

from palace_rl import ACT_DIM, OBS_DIM
from palace_rl.model import load

half = "--half" in sys.argv
args = [a for a in sys.argv[1:] if a != "--half"]
src = args[0] if len(args) > 0 else "rl/runs/best.pt"
out = args[1] if len(args) > 1 else "rl/runs/best.palnet"
magic, dtype = (b"PALNET2\0", "<f2") if half else (b"PALNET1\0", "<f4")
m = load(src)
linears = [l for l in m.state if hasattr(l, "weight")] + [l for l in m.action if hasattr(l, "weight")] + [m.action_out]
with open(out, "wb") as f:
    f.write(magic + struct.pack("<4I", m.hidden, m.layers, OBS_DIM, ACT_DIM))
    for l in linears:
        f.write(l.weight.detach().numpy().astype(dtype).tobytes())
        f.write(l.bias.detach().numpy().astype(dtype).tobytes())
print(f"{src} -> {out} ({dtype}): hidden {m.hidden}, layers {m.layers}, {sum(l.weight.numel() + l.bias.numel() for l in linears):,} weights")
