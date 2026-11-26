# Refresh 'expected' in cases.json from the cmark on PATH (keep it 0.31.2).
# Usage: nix shell nixpkgs#python3 nixpkgs#cmark -c python3 -I review/lib/regen_expected.py review/cases.json
import json, subprocess, sys
path = sys.argv[1]
doc = json.load(open(path))
for c in doc["cases"]:
    c["expected"] = subprocess.run(["cmark", "--unsafe"], input=c["markdown"].encode(), capture_output=True).stdout.decode()
doc["cmark_version"] = subprocess.run(["cmark", "--version"], capture_output=True).stdout.decode().splitlines()[0]
json.dump(doc, open(path, "w"), ensure_ascii=False, indent=1)
print(len(doc["cases"]), "cases refreshed")
