"""Fails when the program needs a DLL that is not part of Windows itself. Needs `pefile`.

    python tools/check_dlls.py [path to exe]
"""
import sys
from pathlib import Path

import pefile

# Runtimes that programs must bring along or install. They may be present on the computer
# that runs this check, so looking for the files would prove nothing.
NOT_WINDOWS = ("vcruntime", "msvcp", "concrt", "vcomp", "mfc", "libgcc", "libstdc", "libwinpthread")

exe = Path(sys.argv[1] if len(sys.argv) > 1 else "target/release/shadowbrowser.exe")
pe = pefile.PE(str(exe))
names = sorted({e.dll.decode().lower() for e in pe.DIRECTORY_ENTRY_IMPORT})
bad = [n for n in names if n.startswith(NOT_WINDOWS)]
print(f"{exe}: {exe.stat().st_size / 2**20:.1f} MB, {len(names)} DLLs")
print("  " + ", ".join(names))
sys.exit(f"needs extra files: {bad}" if bad else 0)
