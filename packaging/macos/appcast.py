"""Sign the final ZIP in the release job, without writing the secret to disk."""
import base64
import os
from pathlib import Path
import plistlib
import re
import subprocess
import sys
import xml.etree.ElementTree as ET
import zipfile

archive = Path("dist/Palace-macOS-ARM64.zip")
tag = sys.argv[1]
if not re.fullmatch(r"v\d+\.\d+\.\d+", tag):
    raise ValueError("Expected a stable vX.Y.Z tag")
with zipfile.ZipFile(archive) as bundle:
    info = plistlib.loads(bundle.read("Palace.app/Contents/Info.plist"))
if info["CFBundleVersion"] != tag[1:] or info["CFBundleShortVersionString"] != tag[1:]:
    raise ValueError("Release tag differs from the packaged version")

key = base64.b64decode(os.environ.pop("SPARKLE_PRIVATE_KEY"), validate=True)
public = subprocess.check_output(["openssl", "pkey", "-pubout", "-outform", "DER"], input=key)
if public != bytes.fromhex("302a300506032b6570032100") + base64.b64decode(info["SUPublicEDKey"]):
    raise ValueError("Signing key does not match the app")
signature = subprocess.check_output(
    ["openssl", "pkeyutl", "-sign", "-rawin", "-inkey", "/dev/stdin", "-in", archive],
    input=key,
)
ns = "http://www.andymatuschak.org/xml-namespaces/sparkle"
ET.register_namespace("sparkle", ns)
rss = ET.Element("rss", version="2.0")
channel = ET.SubElement(rss, "channel")
ET.SubElement(channel, "title").text = "Palace"
item = ET.SubElement(channel, "item")
ET.SubElement(item, "title").text = f"Palace {tag}"
ET.SubElement(item, f"{{{ns}}}version").text = tag[1:]
ET.SubElement(item, f"{{{ns}}}minimumSystemVersion").text = info["LSMinimumSystemVersion"]
enclosure = ET.SubElement(item, "enclosure", {
    "url": f"https://github.com/mtandersson/palace-game/releases/download/{tag}/{archive.name}",
    "length": str(archive.stat().st_size),
    "type": "application/octet-stream",
    f"{{{ns}}}edSignature": base64.b64encode(signature).decode(),
})
ET.indent(rss)
ET.ElementTree(rss).write("dist/appcast.xml", encoding="utf-8", xml_declaration=True)
