# What each code point is to the emphasis flanking rules, asked of the renderer itself:
#   python3 -I review/lib/flanking.py <cmark> <fastmd>   compare the two on every code point
#   python3 -I review/lib/flanking.py --table <cmark>    print cmark's punctuation as ranges
# `x*Cy*z` is emphasis only if C is neither punctuation nor whitespace, ` *Cy*z` if it is no whitespace.
import subprocess, sys

CPS = [c for c in range(0x80, 0x110000) if not 0xD800 <= c <= 0xDFFF]


def classes(cmd):
    out = []
    for lead in ("x", "- "):
        doc = "".join(f"{lead}*{chr(c)}y*z\n\n<!-- -->\n\n" for c in CPS)
        html = subprocess.run(cmd, input=doc.encode(), capture_output=True, check=True).stdout.decode()
        parts = html.split("<!-- -->")[:-1]
        assert len(parts) == len(CPS), (cmd, len(parts))
        out.append(["<em>" in p for p in parts])
    return ["other" if a else "punct" if b else "space" for a, b in zip(*out)]


def ranges(cps):
    r = []
    for c in cps:
        if r and r[-1][1] == c - 1:
            r[-1][1] = c
        else:
            r.append([c, c])
    return r


if __name__ == "__main__":
    if sys.argv[1] == "--table":
        got = classes([sys.argv[2], "--unsafe"])
        print("space", ranges(c for c, k in zip(CPS, got) if k == "space"))
        for a, b in ranges(c for c, k in zip(CPS, got) if k == "punct"):
            print(f"({a:#x}, {b:#x})")
        sys.exit()
    want, got = classes([sys.argv[1], "--unsafe"]), classes([sys.argv[2]])
    bad = [(c, w, g) for c, w, g in zip(CPS, want, got) if w != g]
    for c, w, g in bad[:20]:
        print(f"U+{c:04X}: cmark {w}, fastmd {g}")
    print(f"flanking: {len(CPS)} code points, {len(bad)} differ")
    sys.exit(bool(bad))
