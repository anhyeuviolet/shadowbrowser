"""Builds the files of a release into dist/ and checks them. Needs `pefile`.

    python tools/release.py

A plain `cargo build --release` works too, but writes the builder's folder names (and with
them the Windows account name) into the program. This script leaves them out.
"""
import hashlib
import json
import os
import re
import shutil
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
DIST = ROOT / "dist"
TRIPLE = "x86_64-pc-windows-msvc"


def cargo(*args, **kw):
    return subprocess.run(["cargo", *args], cwd=ROOT, check=True, **kw)


def build():
    home = Path(os.environ.get("CARGO_HOME", Path.home() / ".cargo"))
    # Setting flags here replaces .cargo/config.toml, so crt-static is repeated.
    flags = [
        "-Ctarget-feature=+crt-static",
        f"--remap-path-prefix={Path.home()}=home",
        f"--remap-path-prefix={home}=cargo",
        f"--remap-path-prefix={ROOT}=shadowbrowser",
    ]
    env = {**os.environ, "CARGO_ENCODED_RUSTFLAGS": "\x1f".join(flags)}
    env.pop("SHADOWBROWSER_AS_INVOKER", None)
    # A folder of its own, so that these flags do not invalidate everyday builds.
    cargo("build", "--release", "--locked", "--target-dir", "target/dist", env=env)
    return ROOT / "target/dist/release/shadowbrowser.exe"


def check(exe):
    data = exe.read_bytes().lower()
    for private in {str(Path.home()), Path.home().name, str(ROOT)}:
        for enc in ("utf-8", "utf-16-le"):
            n = data.count(private.lower().encode(enc))
            if n:
                sys.exit(f"the program contains {private!r} {n} times")
    if b'level="requireadministrator"' not in data:
        sys.exit("the program does not ask for administrator rights")
    subprocess.run([sys.executable, ROOT / "tools/check_dlls.py", exe], check=True)


def third_party():
    """Licence texts of every library that ends up in the program."""
    tree = cargo("tree", "--locked", "--target", TRIPLE, "-e", "normal,no-proc-macro",
                 "--prefix", "none", "-f", "{p}", capture_output=True, text=True).stdout
    used = {tuple(l.split()[:2]) for l in tree.splitlines() if l.strip()}
    meta = json.loads(cargo("metadata", "--locked", "--format-version", "1",
                            capture_output=True, text=True, encoding="utf-8").stdout)
    out, without = [], []
    for p in sorted(meta["packages"], key=lambda p: (p["name"], p["version"])):
        if (p["name"], "v" + p["version"]) not in used or p["name"] == "shadowbrowser":
            continue
        folder = Path(p["manifest_path"]).parent
        files = [f for f in sorted(folder.rglob("*"))
                 if f.is_file() and re.match(r"(licen[cs]e|copying|notice|ofl|ufl)", f.name, re.I)
                 and f.suffix.lower() in ("", ".txt", ".md") or f.name.upper().startswith("LICENSE-")]
        head = f"{p['name']} {p['version']}\nLicence: {p['license']}\n{p['repository'] or ''}".rstrip()
        out.append("=" * 78 + "\n" + head + "\n" + "=" * 78 + "\n")
        for f in files:
            text = f.read_text(encoding="utf-8", errors="replace").strip()
            out.append(f"--- {f.relative_to(folder).as_posix()}\n\n{text}\n")
        if not files:
            without.append(p["name"])
    print(f"licences: {len(used) - 1} libraries, no text shipped by: {', '.join(without) or 'none'}")
    return "Libraries contained in ShadowBrowser, with their licences.\n\n" + "\n".join(out)


exe = build()
check(exe)
notices = third_party()
DIST.mkdir(exist_ok=True)
shutil.copy2(exe, DIST / "shadowbrowser.exe")
(DIST / "THIRD-PARTY-LICENSES.txt").write_text(notices, encoding="utf-8", newline="\n")
digest = hashlib.sha256((DIST / "shadowbrowser.exe").read_bytes()).hexdigest()
(DIST / "SHA256SUMS.txt").write_text(f"{digest}  shadowbrowser.exe\n", encoding="ascii", newline="\n")
print(digest)
