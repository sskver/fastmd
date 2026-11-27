# Differential fuzz against cmark 0.31.2 --unsafe.
# Usage: python3 -I review/lib/fuzz.py <head-binary> [<base-binary>]
# Env: FUZZ_SAFE=1 (compare `--safe` with cmark's default safe output instead of --unsafe), FUZZ_N (inputs per set, default 4000), FUZZ_SETS (comma list of set names), FUZZ_MIN (minimize up to N per set, default 3)
import json, os, subprocess, sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from norm import normalize_html
from gen import SETS, generate

HEAD = sys.argv[1]
BASE = sys.argv[2] if len(sys.argv) > 2 else None
N = int(os.environ.get("FUZZ_N", "4000"))
SAFE = os.environ.get("FUZZ_SAFE") == "1"
ONLY = [s for s in os.environ.get("FUZZ_SETS", "").split(",") if s]
MINIMIZE = int(os.environ.get("FUZZ_MIN", "3"))


def conv(binary, md):
    """(html or None, error) - one process per input so an abort only loses that input"""
    try:
        r = subprocess.run([binary] + (["--safe"] if SAFE else []), input=md.encode(), capture_output=True, timeout=10)
    except subprocess.TimeoutExpired:
        return None, "timeout"
    if r.returncode != 0:
        return None, f"signal {-r.returncode}" if r.returncode < 0 else f"exit {r.returncode}"
    return r.stdout.decode(errors="replace"), None


def cmark(md):
    return subprocess.run(["cmark"] + ([] if SAFE else ["--unsafe"]), input=md.encode(), capture_output=True).stdout.decode()


def right(binary, md, ref=None):
    got, err = conv(binary, md)
    if err:
        return False
    return normalize_html(got) == normalize_html(ref if ref is not None else cmark(md))


def minimize(md):
    """delete characters while HEAD stays wrong and BASE stays right (cheap greedy pass)"""
    def bad(s):
        ref = cmark(s)
        return not right(HEAD, s, ref) and right(BASE, s, ref)
    changed = True
    while changed:
        changed = False
        for k in (8, 4, 2, 1):
            i = 0
            while i + k <= len(md):
                t = md[:i] + md[i + k:]
                if t and bad(t):
                    md, changed = t, True
                else:
                    i += 1
    return md


total_new = 0
print(f"{'set':22} {'HEAD':>16} {'no ~~':>16} {'panics':>7}" + (f" {'BASE':>16} {'newly wrong':>12}" if BASE else ""))
for name, seed, mode in SETS:
    if ONLY and name not in ONLY:
        continue
    cases = generate(seed, mode, N)
    ok_h, ok_b, crashes, newly = 0, 0, 0, []
    no_tilde = [0, 0]
    for md in cases:
        ref = cmark(md)
        h, err = conv(HEAD, md)
        if err:
            crashes += 1
        hok = err is None and normalize_html(h) == normalize_html(ref)
        ok_h += hok
        if "~~" not in md:
            no_tilde[0] += hok
            no_tilde[1] += 1
        if BASE:
            b, berr = conv(BASE, md)
            bok = berr is None and normalize_html(b) == normalize_html(ref)
            ok_b += bok
            if bok and not hok:
                newly.append(md)
    line = f"{name:22} {ok_h:>5}/{N} {100*ok_h/N:6.2f}% {no_tilde[0]:>5}/{no_tilde[1]:<5}{'':>4} {crashes:>7}"
    if BASE:
        line += f" {ok_b:>5}/{N} {100*ok_b/N:6.2f}% {len(newly):>12}"
    print(line, flush=True)
    for md in newly[:MINIMIZE]:
        m = minimize(md)
        print(f"    newly wrong: {md!r}\n      minimized: {m!r}\n      head: {conv(HEAD, m)[0]!r}\n      cmark: {cmark(m)!r}", flush=True)
    for md in newly[MINIMIZE:]:
        print(f"    newly wrong: {md!r}")
    total_new += len(newly)

if BASE:
    print(f"newly wrong vs base: {total_new}")
sys.exit(1 if total_new else 0)
