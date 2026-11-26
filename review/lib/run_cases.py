# Golden regression runner. Usage: python3 -I review/lib/run_cases.py <fastmd-binary> [cases.json]
# Each case runs in its own process (stdin -> stdout), so a panic or abort
# only fails that case. Exit status 0 = every 'match' and 'accepted' case passed.
import json, os, subprocess, sys, difflib

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from norm import normalize_html

BIN = sys.argv[1]
CASES = sys.argv[2] if len(sys.argv) > 2 else os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "cases.json")


def run(md):
    try:
        r = subprocess.run([BIN], input=md.encode(), capture_output=True, timeout=20)
    except subprocess.TimeoutExpired:
        return None, "timeout (20 s)"
    if r.returncode != 0:
        why = f"signal {-r.returncode}" if r.returncode < 0 else f"exit {r.returncode}"
        return None, why + ": " + r.stderr.decode(errors="replace").strip()[-200:]
    return r.stdout.decode(errors="replace"), None


def same(a, b):
    return a == b or normalize_html(a) == normalize_html(b)


def check(c, got):
    """True if `got` is acceptable for case c."""
    kind = c.get("kind")
    if c["status"] == "accepted" and kind == "strikethrough":
        return same(got.replace("<del>", "~~").replace("</del>", "~~"), c["expected"])
    if c["status"] == "accepted" and kind == "cmark_quirk":
        return same(got, c["fastmd_expected"])
    if c["status"] == "accepted" and kind == "policy":
        return got.strip() != ""          # documented difference: must not crash, must produce output
    return same(got, c["expected"])


def diff(want, got):
    return "\n".join(difflib.unified_diff(want.splitlines(), got.splitlines(), "want", "got", lineterm="", n=1))


cases = json.load(open(CASES))["cases"]
counts = {"PASS": 0, "FAIL": 0, "XFAIL": 0, "XPASS": 0, "CRASH": 0}
for c in cases:
    got, err = run(c["markdown"])
    if err:
        counts["CRASH"] += 1
        print(f"CRASH {c['id']} [{c['finding']}]: {err}\n  input: {c['markdown']!r}\n")
        continue
    ok = check(c, got)
    want = c.get("fastmd_expected", c["expected"])
    if c["status"] == "known_open":
        if ok:
            counts["XPASS"] += 1
            print(f"XPASS {c['id']} [{c['finding']}]: known-open case now matches cmark - mark it 'match'\n")
        else:
            counts["XFAIL"] += 1
        continue
    if ok:
        counts["PASS"] += 1
    else:
        counts["FAIL"] += 1
        print(f"FAIL {c['id']} [{c['finding']}] ({c['status']}{'/' + c['kind'] if 'kind' in c else ''})")
        print(f"  input: {c['markdown']!r}")
        print("  " + diff(want, got).replace("\n", "\n  ") + "\n")

print(" ".join(f"{k}={v}" for k, v in counts.items()), f"total={len(cases)}")
sys.exit(1 if counts["FAIL"] or counts["CRASH"] else 0)
