# Pathological-input scan. Usage: python3 -I review/lib/patho.py <fastmd-binary>
# Every shape is converted by the CLI in a subprocess (normal 8 MB main-thread
# stack; recursion shapes also with a 2 MB stack, like a typical worker thread).
# Each shape is timed at scale k=1 and k=2 (best of 3). Flags:
#   CRASH  - signal/abort/panic/timeout
#   GROWTH - time(2n)/time(n) above the shape's cap (default 3.0; quadratic is ~4)
#   SLOW   - time(2n) above a generous absolute bound (default 1.0 s)
# 'known' shapes are documented open items: reported, but they do not fail the run
# unless PATHO_STRICT=1. A flagged row is re-timed once (best of 5) before it counts.
import os, resource, subprocess, sys, tempfile, time

BIN = sys.argv[1]
STRICT = os.environ.get("PATHO_STRICT") == "1"
TIMEOUT = float(os.environ.get("PATHO_TIMEOUT", "30"))


def rep(unit, n):
    return unit * n


def nest(open_, mid, close, n):
    return open_ * n + mid + close * n


# (name, gen(k) -> markdown, cap, abs_bound_s, known_reason or None, recursion?)
SHAPES = [
    # raw-HTML floods (round 2-4)
    ("comment flood", lambda k: rep("a <!-- ", 20000 * k), 3.0, 1.0, None, False),
    ("PI flood", lambda k: rep("a <?", 25000 * k), 3.0, 1.0, None, False),
    ("CDATA flood", lambda k: rep("a <![CDATA[", 12500 * k), 3.0, 1.0, None, False),
    ("declaration flood", lambda k: rep("a <!X ", 25000 * k), 3.0, 1.0, None, False),
    ("unclosed attr flood", lambda k: rep("a <a href='", 25000 * k), 3.0, 1.0, None, False),
    # inline floods (round 1-5)
    ("emphasis pairs", lambda k: rep("*a* ", 25000 * k), 3.0, 1.0, None, False),
    ("emphasis openers", lambda k: rep("*a", 25000 * k), 3.0, 1.0, None, False),
    ("link tail flood", lambda k: rep("[](", 25000 * k), 3.0, 1.0, None, False),
    ("autolink flood", lambda k: rep("<http://", 25000 * k), 3.0, 1.0, None, False),
    ("bracket flood", lambda k: "[" + rep("][[", 12500 * k), 3.0, 1.0, None, False),
    ("escaped-star flood", lambda k: rep("***\\", 20000 * k), 3.0, 1.0, None, False),
    ("star-bracket flood", lambda k: rep("***]***", 10000 * k), 3.0, 1.0, None, False),
    ("autolink candidate", lambda k: nest("__<?", "a", "]]>", 20000 * k), 3.0, 1.0, None, False),
    ("unbalanced paren tail", lambda k: rep("(](u)[x]", 10000 * k), 3.0, 1.0, None, False),
    ("paren tail comment", lambda k: rep("(](u)-->[x]", 10000 * k), 3.0, 1.0, None, False),
    ("dead opener links", lambda k: rep("[]()[", 10000 * k), 3.0, 1.0, None, False),
    ("def-line bracket", lambda k: rep("  [x]: /u\n[", 10000 * k), 3.0, 1.0, None, False),
    ("def-line bracket bare", lambda k: rep("[x]: /u\n[", 10000 * k), 3.0, 1.0, None, False),
    ("def-line paren", lambda k: nest("[x]: /u\n([", "a", "-->[x]", 8000 * k), 3.0, 1.0, None, False),
    ("def-line image", lambda k: rep("[x]: /u\n__![", 10000 * k), 3.0, 1.0, None, False),
    ("comment tail link", lambda k: nest("([x]", "a", "<!-- c -->\n](u)<", 10000 * k), 3.0, 1.0, None, False),
    ("autolink bracket", lambda k: rep("<http://](u)[[", 10000 * k), 3.0, 1.0, None, False),
    ("image tail", lambda k: nest("![ \n", "a", "](u)", 20000 * k), 3.0, 1.0, None, False),
    ("cdata tail", lambda k: rep("](u)<?<![CDATA[", 10000 * k), 3.0, 1.0, None, False),
    ("escaped backtick", lambda k: rep(")\\````", 13332 * k), 3.0, 1.0, None, False),
    ("backtick runs", lambda k: "".join("`" * (i % 64 + 1) + "a " for i in range(20000 * k)), 3.0, 1.0, None, False),
    ("reference expansion", lambda k: "[a]: /" + "u" * (40000 * k) + "\n\n" + "[a]" * (10000 * k), 3.0, 1.0, None, False),
    ("links with emphasis", lambda k: rep("[*b*](u) ", 20000 * k), 3.0, 1.0, None, False),
    ("closing run over links", lambda k: rep("*a[](u)", 20000 * k) + "*" * (20000 * k), 3.0, 1.0, None, False),
    ("distinct backtick runs", lambda k: " ".join("`" * j for j in range(64, 64 + int(1000 * k ** 0.5))), 3.0, 1.0, None, False),
    # known quadratic (see the pathological inputs section of the README)
    ("badge flood", lambda k: nest("*[_a", "", "_](u)*", 4000 * k), 5.5, 5.0, "known quadratic (badge flood)", False),
    ("star backtick tail", lambda k: nest("**", "a", "!`***", 20000 * k), 5.5, 5.0, "known quadratic", False),
    ("autolink star", lambda k: nest("***", "a", "]<a@b.c*", 15000 * k), 5.5, 5.0, "known quadratic", False),
    ("quote-list star", lambda k: nest("__1. <http://", "a", "__", 10000 * k), 5.5, 5.0, "known quadratic", False),
    ("odd backtick strong", lambda k: nest("**", "a", "`**", 10000 * k + 1), 5.5, 5.0, "known quadratic (odd n)", False),
    ("underscore escaped paren", lambda k: nest("_", "a", "*\\(_", 12000 * k), 5.5, 5.0, "R6-2 open: quadratic", False),
    # block containers (depth-capped at 1000; linear past the cap)
    ("deep list chain", lambda k: rep("- ", 2000 * k) + "a", 3.8, 1.0, None, True),
    ("deep blockquote chain", lambda k: rep("> ", 4000 * k) + "a", 3.8, 1.0, None, True),
    ("deep quote-list chain", lambda k: rep("> - ", 2500 * k) + "a", 3.8, 1.0, None, True),
    ("ordered chain", lambda k: rep("1. ", 2000 * k), 3.8, 1.0, None, True),
    ("bare > flood", lambda k: rep(">", 40000 * k), 3.0, 2.0, "known slow constant (~36x pulldown)", True),
    ("list then newlines", lambda k: nest("- ", "a", "\n", 13333 * k), 3.0, 2.0, "known slow constant", True),
    ("indented nested list", lambda k: "".join(" " * (2 * i) + "- a\n" for i in range(200 * k)), 11.0, 5.0, "known depth x size (size grows 4x)", True),
    ("marker nested list", lambda k: ("  - " * (200 * k) + "a") * (200 * k), 20.0, 5.0, "known depth x size", True),
    # inline nesting (recursion)
    ("nested images", lambda k: nest("![", "a", "](u)", 25000 * k), 3.0, 1.0, "R6-1 open: stack overflow at ~50k on a 2 MB stack", True),
    ("nested link+image", lambda k: nest("[![", "a", "](i)](u)", 25000 * k), 3.0, 1.0, "R6-1 open: stack overflow", True),
    ("nested emphasis", lambda k: nest("*a ", "b", " a*", 12500 * k), 3.0, 1.0, "R6-2 open: quadratic in depth", True),
    ("nested strong", lambda k: nest("**a ", "b", " a**", 12500 * k), 3.0, 1.0, "R6-2 open: quadratic in depth", True),
    ("nested brackets", lambda k: nest("[", "a", "]", 50000 * k), 3.0, 1.0, None, True),
    ("nested links", lambda k: nest("[", "a", "](u)", 50000 * k), 3.0, 1.0, None, True),
    ("20k nested quotes", lambda k: rep(">", 10000 * k) + " a\n", 3.8, 1.0, None, True),
]


def time_once(path, stack_bytes):
    def limit():
        if stack_bytes:
            resource.setrlimit(resource.RLIMIT_STACK, (stack_bytes, stack_bytes))
    t0 = time.perf_counter()
    try:
        r = subprocess.run([BIN, path], stdout=subprocess.DEVNULL, stderr=subprocess.PIPE, timeout=TIMEOUT, preexec_fn=limit)
    except subprocess.TimeoutExpired:
        return None, f"timeout >{TIMEOUT:.0f}s"
    dt = time.perf_counter() - t0
    if r.returncode != 0:
        tail = r.stderr.decode(errors="replace").strip().splitlines()[-1:] or [""]
        what = f"signal {-r.returncode}" if r.returncode < 0 else f"exit {r.returncode}"
        return None, f"{what} {tail[0][:60]}"
    return dt, None


def best(path, reps, stack):
    ts = []
    for _ in range(reps):
        t, err = time_once(path, stack)
        if err:
            return None, err
        ts.append(t)
    return min(ts), None


def measure(gen, stack, reps):
    with tempfile.TemporaryDirectory() as d:
        out = []
        for k in (1, 2):
            p = os.path.join(d, f"in{k}.md")
            with open(p, "w") as fh:
                fh.write(gen(k))
            size = os.path.getsize(p)
            t, err = best(p, reps, stack)
            if err:
                return None, None, size, err
            out.append(t)
        return out[0], out[1], size, None


failures, known_hits = 0, 0
print(f"{'shape':30} {'stack':>5} {'2n size':>9} {'t(n)':>9} {'t(2n)':>9} {'ratio':>6}  verdict")
for name, gen, cap, abs_s, known, recursion in SHAPES:
    for stack, label in ([(0, "8M")] + ([(2 << 20, "2M")] if recursion else [])):
        t1, t2, size, err = measure(gen, stack, 3)
        flags = []
        if err:
            flags.append("CRASH " + err)
        else:
            ratio = t2 / t1 if t1 > 0 else 0
            if ratio > cap or t2 > abs_s:
                t1b, t2b, _, err2 = measure(gen, stack, 5)   # re-time once before believing it
                if err2:
                    flags.append("CRASH " + err2)
                else:
                    t1, t2, ratio = t1b, t2b, t2b / t1b if t1b > 0 else 0
                    if ratio > cap:
                        flags.append(f"GROWTH>{cap}")
                    if t2 > abs_s:
                        flags.append(f"SLOW>{abs_s}s")
        verdict = "ok" if not flags else " ".join(flags)
        if flags:
            if known:
                known_hits += 1
                verdict += f"  (known: {known})"
            else:
                failures += 1
        if err:
            print(f"{name:30} {label:>5} {size:>9} {'-':>9} {'-':>9} {'-':>6}  {verdict}", flush=True)
        else:
            print(f"{name:30} {label:>5} {size:>9} {t1*1000:8.1f}ms {t2*1000:8.1f}ms {t2/t1 if t1 else 0:6.2f}  {verdict}", flush=True)

print(f"\nunexpected: {failures}  known open hits: {known_hits}")
sys.exit(1 if failures or (STRICT and known_hits) else 0)
