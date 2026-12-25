"""Bind the service worker to exactly one static bundle."""
import base64
import hashlib
import json
from pathlib import Path

out = Path("target/web")
assets = {}
for name in (
    "index.html", "gl.js", "palace.wasm", "tables.js", "tables.json", "table-worker.js",
    "manifest.webmanifest", "icon.png", "icon-192.png", "icon-512.png",
    "icon-maskable-512.png", "apple-touch-icon.png",
):
    digest = hashlib.sha256((out / name).read_bytes()).digest()
    assets[name] = "sha256-" + base64.b64encode(digest).decode()

source = "const ASSETS = " + json.dumps(assets) + ";\n" + Path("web/sw.js").read_text()
version = hashlib.sha256(source.encode()).hexdigest()
(out / "sw.js").write_text(f'const VERSION = "{version}";\n' + source)
