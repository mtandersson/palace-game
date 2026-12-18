"""Live view of a training run: watch the network take shape as it trains.

Serves a local page that follows the newest checkpoint of any run under
rl/runs (behaviour cloning or reinforcement learning). Every checkpoint
becomes a frame: the network graph with its strongest connections, the
first layer as a zone × rank heatmap, and the training curves. A slider
and Play button replay the run from the first checkpoint.

    nix develop .#rl -c python rl/live.py          # http://127.0.0.1:6007
"""
import argparse
import io
import json
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from urllib.parse import parse_qs, urlparse

from timelapse import Frame, checkpoints, first_layer_scale, read_metrics

RUNS = Path(__file__).parent / "runs"

PAGE = """<!doctype html>
<html lang="en"><head><meta charset="utf-8"><title>Palace RL — live</title>
<style>
 body { font: 14px system-ui, sans-serif; margin: 16px; background: #fafafa; color: #222; }
 header { display: flex; gap: 12px; align-items: center; flex-wrap: wrap; }
 select, button { font: inherit; padding: 3px 8px; }
 input[type=range] { width: 420px; }
 img { display: block; margin-top: 10px; max-width: 100%; border: 1px solid #ddd; background: #fff; }
 #status { color: #666; }
</style></head><body>
<header>
 <label>Run <select id="run"></select></label>
 <button id="play">▶ Play</button>
 <input id="epoch" type="range" min="0" max="0" value="0" aria-label="Checkpoint">
 <span id="label"></span>
 <label><input id="follow" type="checkbox" checked> follow newest</label>
 <span id="status"></span>
</header>
<img id="frame" alt="network at the selected checkpoint">
<script>
const $ = id => document.getElementById(id);
let epochs = [], playing = null;
async function json(url) { return (await fetch(url)).json(); }
async function loadRuns() {
  const runs = await json('/runs');
  const cur = $('run').value;
  $('run').innerHTML = runs.map(r => `<option>${r}</option>`).join('');
  $('run').value = runs.includes(cur) ? cur : runs[0] || '';
}
function show(i) {
  if (!epochs.length) { $('label').textContent = 'no checkpoints yet'; return; }
  $('epoch').value = i;
  $('label').textContent = `epoch ${epochs[i]} (${+i + 1}/${epochs.length})`;
  $('frame').src = `/frame.png?run=${encodeURIComponent($('run').value)}&epoch=${epochs[i]}`;
}
async function refresh() {
  await loadRuns();
  if (!$('run').value) { $('status').textContent = 'no runs in rl/runs yet'; return; }
  const info = await json('/epochs?run=' + encodeURIComponent($('run').value));
  const grew = info.epochs.length !== epochs.length;
  epochs = info.epochs;
  $('epoch').max = Math.max(0, epochs.length - 1);
  $('status').textContent = info.last ? info.last : '';
  if (grew && $('follow').checked && !playing) show(epochs.length - 1);
}
$('epoch').oninput = e => { $('follow').checked = false; show(e.target.value); };
$('run').onchange = () => { epochs = []; refresh(); };
$('play').onclick = () => {
  if (playing) { clearInterval(playing); playing = null; $('play').textContent = '▶ Play'; return; }
  $('follow').checked = false; $('play').textContent = '❚❚ Pause';
  let i = 0; show(i);
  playing = setInterval(() => {
    i += 1;
    if (i >= epochs.length) { clearInterval(playing); playing = null; $('play').textContent = '▶ Play'; return; }
    show(i);
  }, 700);
};
refresh(); setInterval(refresh, 5000);
</script></body></html>
"""


class Renderer:
    """Matplotlib is not thread-safe: one figure, one lock, a PNG cache."""

    def __init__(self):
        self.lock = threading.Lock()
        self.cache = {}

    def png(self, run: Path, epoch: int) -> bytes:
        ckpts = dict(checkpoints(run))
        path = ckpts[epoch]
        last = max(ckpts)
        key = (run.name, epoch, path.stat().st_mtime, last)
        with self.lock:
            if key not in self.cache:
                frame = Frame(run.name)
                frame.draw(epoch, path, read_metrics(run), last, first_layer_scale(ckpts[last]))
                buf = io.BytesIO()
                frame.fig.savefig(buf, format="png", dpi=85)
                import matplotlib.pyplot as plt
                plt.close(frame.fig)
                self.cache[key] = buf.getvalue()
            return self.cache[key]


RENDER = Renderer()


def run_dir(query) -> Path:
    name = query.get("run", [""])[0]
    path = (RUNS / name).resolve()
    if path.parent != RUNS.resolve() or not path.is_dir():
        raise FileNotFoundError(name)
    return path


class Handler(BaseHTTPRequestHandler):
    def send(self, body: bytes, kind: str, code: int = 200):
        self.send_response(code)
        self.send_header("Content-Type", kind)
        self.send_header("Cache-Control", "no-store" if "json" in kind or "html" in kind else "max-age=3600")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def do_GET(self):
        url = urlparse(self.path)
        q = parse_qs(url.query)
        try:
            if url.path == "/":
                self.send(PAGE.encode(), "text/html; charset=utf-8")
            elif url.path == "/runs":
                runs = sorted((p for p in RUNS.glob("*") if p.is_dir() and checkpoints(p)),
                              key=lambda p: -max(c.stat().st_mtime for _, c in checkpoints(p)))
                self.send(json.dumps([p.name for p in runs]).encode(), "application/json")
            elif url.path == "/epochs":
                run = run_dir(q)
                metrics = read_metrics(run)
                last = ""
                if metrics:
                    m = metrics[-1]
                    parts = [f"epoch {m['epoch']}"]
                    if "val_acc" in m:
                        parts.append(f"agrees {m['val_acc']:.1%}")
                    for k in ("easy", "medium", "hard", "self"):
                        if f"score_{k}" in m:
                            parts.append(f"vs {k} {m[f'score_{k}']:.1%}")
                    last = " · ".join(parts)
                body = {"epochs": [e for e, _ in checkpoints(run)], "last": last}
                self.send(json.dumps(body).encode(), "application/json")
            elif url.path == "/frame.png":
                self.send(RENDER.png(run_dir(q), int(q["epoch"][0])), "image/png")
            else:
                self.send(b"not found", "text/plain", 404)
        except (FileNotFoundError, KeyError, ValueError) as e:
            self.send(f"not found: {e}".encode(), "text/plain", 404)

    def log_message(self, *args):
        pass


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--port", type=int, default=6007)
    args = ap.parse_args()
    RUNS.mkdir(exist_ok=True)
    print(f"live view on http://127.0.0.1:{args.port}", flush=True)
    ThreadingHTTPServer(("127.0.0.1", args.port), Handler).serve_forever()


if __name__ == "__main__":
    main()
