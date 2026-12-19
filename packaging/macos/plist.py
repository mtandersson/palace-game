import plistlib
import sys
import tomllib
from pathlib import Path

version = tomllib.loads(Path("Cargo.toml").read_text())["package"]["version"]
key = Path(__file__).with_name("public-key.txt").read_text().strip()
Path(sys.argv[1]).write_bytes(plistlib.dumps({
    "CFBundleIdentifier": "io.github.mtandersson.Palace",
    "CFBundleName": "Palace",
    "CFBundleExecutable": "Palace",
    "CFBundlePackageType": "APPL",
    "CFBundleIconFile": "Palace",
    "CFBundleShortVersionString": version,
    "CFBundleVersion": version,
    "LSMinimumSystemVersion": "12.0",
    "NSHighResolutionCapable": True,
    "SUFeedURL": "https://github.com/mtandersson/palace-game/releases/latest/download/appcast.xml",
    "SUPublicEDKey": key,
    "SUEnableAutomaticChecks": True,
    "SUAutomaticallyUpdate": True,
    "SUVerifyUpdateBeforeExtraction": True,
}))
