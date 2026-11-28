#!/usr/bin/env bash
# adversarial footnote battery: generate inputs that probe the seams of the
# footnote code (gather loop, backref splice, depth cap, dry-run-from-inside-
# a-body, label caps, per-candidate scan bounds), then run every one through
# the DEBUG binary - overflow checks and debug_assert! catch what release
# wraps silently. this battery is what found the quadratic label scan and the
# cap asymmetry (refs cap at 1000, definitions do not) during the 0.2.0 work.
#
#   nix shell nixpkgs#cargo nixpkgs#rustc nixpkgs#python3 -c scripts/nasty.sh
#   (or just scripts/nasty.sh from a nix develop shell) - every input must exit 0
# no output comparison here: the agreement side is fuzzgfm.sh's job, and the
# cap semantics are pinned by the footnotes_match_cmark_gfm unit test.
set -euo pipefail
here=$(cd "$(dirname "$0")/.." && pwd)
cd "$here"

cargo build --quiet            # debug profile: assertions on
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

python3 -I - "$tmp" <<'PY'
import os, sys
d = sys.argv[1]
def w(n, s): open(os.path.join(d, n), "w").write(s)
w("deepnest.md", "".join(" "*(4*i) + f"[^a{i}]: note {i}\n\n" for i in range(300)))
w("deepnest1000.md", "".join(" "*(4*i) + f"[^a{i}]: n\n\n" for i in range(1000)))
w("blankalt.md", "[^a]: x\n" + ("\n    y\n"*30000))
w("manyrefs.md", ("Ref [^a]\n"*50000) + "\n[^a]: note.")
w("manydefs.md", "".join(f"[^d{i}] " for i in range(50000)) + "\n\n" + "".join(f"[^d{i}]: n{i}.\n" for i in range(50000)))
w("longlabel1000.md", "[^" + "y"*1000 + "]: d\n\nRef [^" + "y"*1000 + "]")
w("longlabel1m.md", "[^" + "a"*1000000 + "] x [^" + "b"*1000000 + "]")
w("unclosed.md", ("[^" + "a"*500)*20000)
w("refparen.md", "[^a](" * 200000)
w("refparenx.md", "[^a](x" * 200000)
w("refparenword.md", "[^a](" * 100000 + "a" * 900000)
w("refparentitle.md", '[^a]( "t' * 150000)
# the leaf tracker behind the lazy-continuation decision (src/leaf.rs): chains
# past its 16-level cap, long bodies, and every line a candidate
w("leafdeep.md", ("> " * 20 + "- " * 20 + "```\n") + ("> " * 20 + "x\n") * 2000 + "t\n")
w("leafdeep2.md", "".join(("> " * (i % 40)) + "- ```\n" + ("> " * (i % 40)) + "  x\nt\n" for i in range(3000)))
w("leafquotebody.md", ">```\n" + (">x\n" * 200000) + "t\n")
w("leafhtmlbody.md", "> <div>\n" + ("> x\n" * 200000) + "t\n")
w("leafmixed.md", "".join(l + "\n" for _ in range(20000) for l in ["> - <!--", ">   x", "> -->", "> - ```", ">   y", ">   ```", "z"]))
w("selfcycle.md", "[^a]: [^a] " * 2000 + "\n\n[^a]: real note")
w("cyclepair.md", "[^a]: see [^b]\n[^b]: see [^a]\n\nRef [^a]")
w("rawp.md", "[^a]: text </p> more </p>\n\nRef [^a]")
w("fwddeep.md", "Ref [^q]\n\n" + "".join(f"[^z{i}]: [^q] body\n\n    [^z{i+1}]: nested\n\n" for i in range(200)))
w("insidelist.md", "".join(f"{'-' if i%2 else '*'} [^l{i}]: def\n\n" for i in range(5000)))
w("lazydef.md", "para\n[^a]: lazy def\n\n[^b]: [^a] ref\n\nRef [^b]")
w("altflood.md", ("![i[^a]a](u) " * 20000) + "\n\n[^a]: n")
w("consec.md", "[^a]:\n" * 100000)
w("splicerace.md", "[^a]: p1\n\n    p2\n\n    ```\n\n    code\n\n" + "Ref [^a]\n")
w("empties.md", "[^]:\n[^ ]:\n[^[]:\n[^]]:\n[^\\]:\n\nRef [^[] [^]] [^\\]")
w("hugebody.md", "[^a]: " + ("x"*100 + "\n    ")*20000 + "\n\nRef [^a]")
w("tablegrid.md", "|a|b|\n|-|-|\n" + ("|[^a]|[^a]|\n"*10000) + "\n[^a]: n")
w("dryrunmany.md", "Ref [^x] [^y] [^z]\n\n" + "".join(f"[^{c}{i}]: d\n\n" for c in "xyz" for i in range(3000)))
PY

fail=0
for f in "$tmp"/*.md; do
  printf '%-22s %6d KB  ' "$(basename "$f")" "$(( $(wc -c <"$f") / 1024 ))"
  start=$(date +%s%N)
  out=$(timeout 20 ./target/debug/fastmd --gfm <"$f" 2>&1 >/dev/null) || {
    rc=$?
    if [ $rc = 124 ]; then echo "HANG >20s"; else echo "CRASH rc=$rc: $(echo "$out" | grep -m1 -E 'panicked|overflow' | head -c 120)"; fi
    fail=1
    continue
  }
  echo "ok $(( ($(date +%s%N) - start) / 1000000 ))ms"
done
# deepnest1000 is expected to pass but be slow (depth-squared body re-parse,
# the footnote sibling of the indented-list-depth shape): watch the number
[ $fail = 0 ] && echo "NASTY: all pass" || { echo "NASTY: failures above"; exit 1; }
