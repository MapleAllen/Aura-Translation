"""Single-file DEFLATE 9 with fixed ZIP metadata, as in Stage 0."""
import json
import sys
import zipfile
from pathlib import Path

for name in ("standalone", "dsh"):
    root = Path(sys.argv[1]) / name
    exe = root / "aura-desktop.exe"
    data = exe.read_bytes()
    archive = exe.with_suffix(".zip")
    with zipfile.ZipFile(archive, "x") as z:
        z.writestr(zipfile.ZipInfo(exe.name), data, zipfile.ZIP_DEFLATED, 9)
    with zipfile.ZipFile(archive) as z:
        assert z.read(exe.name) == data
    result = {"exe": len(data), "zip": archive.stat().st_size}
    (root / "size.json").write_text(json.dumps(result), encoding="utf-8")
    print(name, result)
