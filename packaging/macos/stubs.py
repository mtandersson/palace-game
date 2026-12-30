"""Write link stubs for the libraries in libraries.toml, in place of Apple's SDK."""
import json
from pathlib import Path
import sys
import tomllib

out = Path(sys.argv[1])
libraries = tomllib.loads(Path(__file__).with_name("libraries.toml").read_text())
sdk = libraries.pop("sdk")
out.mkdir(parents=True, exist_ok=True)
(out / "SDKSettings.json").write_text(json.dumps({"Version": sdk, "MinimalDisplayName": sdk}))
for path, library in libraries.items():
    path = Path(path)
    if path.suffix == ".dylib":
        stub = out / "usr/lib" / (path.name.split(".")[0] + ".tbd")
    else:
        stub = out / "System/Library/Frameworks" / f"{path.name}.framework" / f"{path.name}.tbd"
    stub.parent.mkdir(parents=True, exist_ok=True)
    stub.write_text(f"""--- !tapi-tbd
tbd-version: 4
targets: [ arm64-macos ]
install-name: '{path}'
current-version: {library["current"]}
compatibility-version: {library["compatibility"]}
exports:
  - targets: [ arm64-macos ]
    symbols: [ {", ".join(f"'{name}'" for name in library["symbols"])} ]
...
""")
