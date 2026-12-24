"""Downloads the reader for handwriting as the app does: hand_reader.py <folder>"""
import hashlib, json, pathlib, sys, urllib.request

to = pathlib.Path(sys.argv[1])
here = pathlib.Path(__file__).resolve()
files = json.loads((here.parents[2] / "model_manifest.json").read_text(encoding="utf-8"))["files"]
for f in files:
    if f["group"] == "ocr-hand":
        b = urllib.request.urlopen(f["url"], timeout=120).read()
        assert hashlib.sha256(b).hexdigest() == f["sha256"], f["target"]
        (to / f["target"]).write_bytes(b)
        print(f["target"], len(b))
