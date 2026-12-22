"""Stage immutable same-origin data for Pages. Never commit the generated files."""
import hashlib
import json
from pathlib import Path
import subprocess
import sys

out = Path("target/web/tables")
out.mkdir(parents=True, exist_ok=True)
for info in json.loads(Path("web/tables.json").read_text()):
    target = out / (info["sha"] + ".packed")
    source = sys.argv[1] + "/" + info["name"].lower() + "-v1.packed" if len(sys.argv) > 1 else (
        "https://github.com/mtandersson/palace-game/releases/download/" + info["asset"]
    )
    if source.startswith("https://"):
        subprocess.run(["curl", "-fsSL", "--retry", "3", "-o", target, source], check=True)
    else:
        import shutil
        shutil.copyfile(source, target)
    with target.open("rb") as f:
        if target.stat().st_size != info["size"] or hashlib.file_digest(f, "sha256").hexdigest() != info["sha"]:
            raise SystemExit("Incorrect table for " + info["name"])
