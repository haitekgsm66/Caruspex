"""Prepares the update files of a release in one folder (the release job).

    python tools/release_assets.py <version> <folder>

The folder holds the packages of all three builds and, next to the update
packages, their signatures (<file>.sig from `tauri signer sign`). The script

1. checks every signature against the two public keys built into the app
   (PUBLIC_KEY and BACKUP_PUBLIC_KEY in app/src-tauri/src/update.rs), so a
   release signed with a wrong key fails here instead of on the users'
   computers, and says which of the two signed it,
2. writes latest.json: version, the change list of changelog/<version>.md
   (German and English part), the date and per platform the download
   address and the signature,
3. copies the user-facing files to names without the version, so
   https://github.com/haitekgsm66/Caruspex/releases/latest/download/<name>
   always gives the newest one.

--key <base64> checks against another public key instead of both (for a local test with a
throwaway key). Needs the Python package `cryptography`.
"""

from __future__ import annotations

import base64
import datetime
import hashlib
import json
import os
import re
import shutil
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
DOWNLOAD = "https://github.com/haitekgsm66/Caruspex/releases/download/v{version}/{name}"

# Manifest key -> the package the app installs on that platform.
UPDATE_PACKAGES = {
    "windows-x86_64": "Caruspex-{version}-windows-x64-setup.exe",
    "linux-x86_64": "Caruspex-{version}-linux-x86_64.AppImage",
    "darwin-aarch64": "Caruspex-{version}-macos.app.tar.gz",
}

# Versioned file -> stable name for releases/latest/download/<name>.
STABLE_NAMES = {
    "Caruspex-{version}-windows-x64-setup.exe": "Caruspex-windows-x64-setup.exe",
    "Caruspex-{version}-windows-x64.zip": "Caruspex-windows-x64.zip",
    "Caruspex-{version}-macos.dmg": "Caruspex-macos.dmg",
    "Caruspex-{version}-linux-x86_64.AppImage": "Caruspex-linux-x86_64.AppImage",
    "Caruspex-{version}-linux-amd64.deb": "Caruspex-linux-amd64.deb",
    "caruspex_cli-{version}-windows-x64.zip": "caruspex_cli-windows-x64.zip",
    "caruspex_cli-{version}-linux-x86_64.tar.gz": "caruspex_cli-linux-x86_64.tar.gz",
    "caruspex_cli-{version}-macos.tar.gz": "caruspex_cli-macos.tar.gz",
}


def fail(message: str) -> None:
    print(message, file=sys.stderr)
    sys.exit(1)


def embedded_public_keys() -> dict[str, str]:
    """The keys the app accepts, by the name of their constant."""
    text = open(os.path.join(ROOT, "app", "src-tauri", "src", "update.rs"), encoding="utf-8").read()
    keys = {}
    for name in ("PUBLIC_KEY", "BACKUP_PUBLIC_KEY"):
        match = re.search(rf'^const {name}: &str =\s*"([A-Za-z0-9+/=]*)";', text, re.M)
        if not match:
            fail(f"{name} not found in app/src-tauri/src/update.rs")
        if match.group(1):
            keys[name] = match.group(1)
    if "PUBLIC_KEY" not in keys:
        fail("PUBLIC_KEY in app/src-tauri/src/update.rs is empty")
    return keys


def minisign_lines(text_b64: str) -> list[str]:
    """The lines of a minisign file that tauri wrote as one base64 string."""
    return base64.b64decode(text_b64.strip()).decode("utf-8").strip().splitlines()


def verify(path: str, signature_b64: str, public_keys: dict[str, str]) -> str:
    """Checks a minisign signature the way the app does (minisign-verify) and
    gives the name of the key that made it."""
    from cryptography.exceptions import InvalidSignature
    from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PublicKey

    keys = {name: base64.b64decode(minisign_lines(text)[1]) for name, text in public_keys.items()}
    lines = minisign_lines(signature_b64)
    if len(lines) < 4 or not lines[2].startswith("trusted comment: "):
        fail(f"{path}: the signature file is malformed")
    sig = base64.b64decode(lines[1])
    algorithm, key_id, signature = sig[:2], sig[2:10], sig[10:74]
    signer = next((name for name, key in keys.items() if key[2:10] == key_id), None)
    if signer is None:
        expected = " or ".join(key[2:10][::-1].hex().upper() for key in keys.values())
        fail(f"{path}: signed with key {key_id[::-1].hex().upper()}, the app expects {expected}")
    if algorithm != b"ED":
        fail(f"{path}: not a prehashed signature, the app refuses it")
    digest = hashlib.blake2b(open(path, "rb").read(), digest_size=64).digest()
    public = Ed25519PublicKey.from_public_bytes(keys[signer][10:42])
    trusted = lines[2][len("trusted comment: "):].encode("utf-8")
    try:
        public.verify(signature, digest)
        public.verify(base64.b64decode(lines[3]), signature + trusted)
    except InvalidSignature:
        fail(f"{path}: the signature does not match")
    return signer


def release_notes(version: str) -> str:
    path = os.path.join(ROOT, "changelog", f"{version}.md")
    notes = open(path, encoding="utf-8").read().strip()
    for part in ("## Deutsch", "## English"):
        if part not in notes:
            fail(f"{path} has no '{part}' part")
    return notes


def main() -> int:
    arguments = sys.argv[1:]
    keys = embedded_public_keys()
    if "--key" in arguments:
        at = arguments.index("--key")
        keys = {"--key": arguments[at + 1]}
        del arguments[at : at + 2]
    if len(arguments) != 2:
        print(__doc__, file=sys.stderr)
        return 2
    version, folder = arguments

    platforms = {}
    for platform, pattern in UPDATE_PACKAGES.items():
        name = pattern.format(version=version)
        path = os.path.join(folder, name)
        if not os.path.isfile(path):
            fail(f"{name} is missing")
        if not os.path.isfile(path + ".sig"):
            fail(f"{name}.sig is missing, the package was not signed")
        signature = open(path + ".sig", encoding="utf-8").read().strip()
        signer = verify(path, signature, keys)
        # The app refuses a package whose signed file name is not the
        # download name with this version in it (update::check_signed_name),
        # so a mismatch here would strand every installation.
        trusted = minisign_lines(signature)[2]
        if f"file:{name}" not in trusted.split("\t") or f"-{version}-" not in name:
            fail(f"{name}: the signature names another file ({trusted}), the app would refuse it")
        platforms[platform] ={"url": DOWNLOAD.format(version=version, name=name), "signature": signature}
        print(f"{platform}: {name} signature ok ({signer})")

    manifest = {
        "version": version,
        "notes": release_notes(version),
        "pub_date": datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
        "platforms": platforms,
    }
    with open(os.path.join(folder, "latest.json"), "w", encoding="utf-8", newline="\n") as f:
        json.dump(manifest, f, ensure_ascii=False, indent=2)
        f.write("\n")
    print("latest.json written")

    for pattern, stable in STABLE_NAMES.items():
        name = pattern.format(version=version)
        if not os.path.isfile(os.path.join(folder, name)):
            fail(f"{name} is missing")
        shutil.copyfile(os.path.join(folder, name), os.path.join(folder, stable))
        print(f"{name} -> {stable}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
