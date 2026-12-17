"""Exercise the release signer with disposable keys on Linux."""
import base64
import os
from pathlib import Path
import plistlib
import subprocess as sp
import tempfile
import xml.etree.ElementTree as ET
import zipfile

signer = Path(__file__).with_name("appcast.py").resolve()
with tempfile.TemporaryDirectory() as work:
    os.chdir(work)
    Path("dist").mkdir()
    archive = Path("dist/Palace-macOS-ARM64.zip")
    key = sp.check_output(["openssl", "genpkey", "-algorithm", "ED25519"])
    public = sp.check_output(["openssl", "pkey", "-pubout", "-outform", "DER"], input=key)
    Path("public.der").write_bytes(public)
    with zipfile.ZipFile(archive, "w") as bundle:
        bundle.writestr("Palace.app/Contents/Info.plist", plistlib.dumps({
            "CFBundleVersion": "0.1.0", "CFBundleShortVersionString": "0.1.0",
            "SUPublicEDKey": base64.b64encode(public[-32:]).decode(),
            "LSMinimumSystemVersion": "12.0",
        }))
    os.environ["SPARKLE_PRIVATE_KEY"] = base64.b64encode(key).decode()
    sp.run(["python3", signer, "v0.1.0"], check=True)
    entry = ET.parse("dist/appcast.xml").find("./channel/item/enclosure")
    assert entry.get("url").endswith("/v0.1.0/" + archive.name)
    assert int(entry.get("length")) == archive.stat().st_size
    Path("sig").write_bytes(base64.b64decode(entry.get(
        "{http://www.andymatuschak.org/xml-namespaces/sparkle}edSignature")))
    verify = ["openssl", "pkeyutl", "-verify", "-rawin", "-pubin", "-keyform", "DER",
              "-inkey", "public.der", "-sigfile", "sig", "-in", archive]
    sp.run(verify, check=True)
    with archive.open("ab") as f:
        f.write(b"tamper")
    assert sp.run(verify, capture_output=True).returncode != 0
