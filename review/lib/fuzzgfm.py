# Differential fuzz of the GFM extensions against cmark-gfm.
# Usage: python3 -I review/lib/fuzzgfm.py <binary>
# Env: FUZZ_N (inputs per set, default 4000), FUZZ_MIN (failures to minimize, default 5), GFM_EXT (extensions, default "table,tasklist")
import os, random, subprocess, sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from norm import normalize_html

BIN = sys.argv[1]
N = int(os.environ.get("FUZZ_N", "4000"))
MINIMIZE = int(os.environ.get("FUZZ_MIN", "5"))
EXT = [e for e in os.environ.get("GFM_EXT", "table,tasklist").split(",") if e]

# tildes only appear in the tilde sets: they are compared without the plain-mode skip rule
TABLE_TOK = ["|", "|", "|", "-", "--", "---", ":", ":-", "-:", ":-:", " ", " ", "  ", "\t", "\n", "\n", "\n", "\n\n",
             "a", "b", "foo", "x y", "1", "\\|", "\\", "`", "`a|b`", "*", "**", "_", "[x]", "[x]: /u", "<b>", "&amp;",
             "> ", "- ", "* ", "1. ", "2. ", "# ", "    ", "```", "<div>", "<span>", "===", "***", "  - ", "   > ",
             "- [ ] ", "- [x] ", "[ ] ", "[x] ", "[X] ", "1. [ ] ", "[ ]", "[x]"]
TILDE_TOK = ["~", "~~", "~~~", "~~~~", "a", "b", "foo", " ", " ", "  ", "\n", "*", "**", "_", "__", "`", "``", "[", "]", "](u)", "![", "<b>", "&amp;", "\\", "\\~", ".", ",", "http://a.b/c~d", "www.a.b", "a@b.cc", "\u00e9", "\U0001F344", "(", ")", "'", "\"", "-", "# ", "> ", "- "]

AUTO_TOK = ["www.a.b", "www.example.com/x_y", "http://a.b/c", "https://x.y/z?q=1&r=2", "ftp://f.g", "HTTP://A.B", "www.", "www", "http://", "://",
            "a@b.cc", "x.y+z@d-e.org", "mailto:", "xmpp:", "@", "a@", "@b.cc", "me@", ".", ",", ";", ":", "?", "!", "'", "\"", "(", ")", "((", "))",
            "_", "__", "*", "**", "[", "]", "![", "](u)", "[t](", "<", ">", "<b>", "`", "``", "&amp;", "&lt;", "&copy;", "&#38;", "&x1;", "\\", "\\_", "\\*",
            "/", "-", "--", "=", "#", "%20", "a", "b", "foo", "xhttp", "x", "1", " ", " ", " ", "  ", "\n", "\n", "\n\n", "> ", "- ", "1. ", "# ",
            "ü", "é", " ", "\t"]
if "footnotes" in EXT:
    TABLE_TOK += ["[^a]", "[^b]", "[^a]:", "[^b]: n\n", "[^]", "[^ ]", "[^a\\]b]", "[^a](", " [^c]: def\n", "[^c]"]
# structured: a header row, a delimiter row and a few body rows with random noise
CELL = ["a", "b", "foo", " ", "`x`", "*e*", "\\|", "", "x y", "[x]", "&amp;", "<b>c</b>"]
DELIM = ["-", "--", "---", ":-", "-:", ":-:", " - ", " :-: ", ":--", "--:", "- -", "-:-", "x", ""]


def row(k):
    cells = [random.choice(CELL) for _ in range(k)]
    lead = random.choice(["|", "| ", "", " |"])
    trail = random.choice(["|", " |", "", " "])
    return lead + random.choice(["|", " | "]).join(cells) + trail


def structured():
    k = random.randint(1, 4)
    lines = []
    if random.random() < 0.3:
        lines.append(random.choice(["intro", "intro line", "> q", "- item", "1. item", "# h", ""]))
    lines.append(row(random.choice([k, k, k, k + 1, max(1, k - 1)])))
    d = [random.choice(DELIM) for _ in range(k if random.random() < 0.85 else k + 1)]
    lead = random.choice(["|", "| ", "", " |"])
    lines.append(lead + random.choice(["|", " | "]).join(d) + random.choice(["|", "", " |"]))
    for _ in range(random.randint(0, 4)):
        lines.append(random.choice([row(k), row(random.randint(1, 5)), "plain", "", "> q", "- li", "# h", "    code", "---", "<div>", "2. x", "```"]))
    sep = "\n"
    text = sep.join(lines) + random.choice(["", "\n", "\n\nafter"])
    if random.random() < 0.15:  # nest in a container
        pre = random.choice(["> ", "- ", "  ", "1. "])
        text = "\n".join((pre if i == 0 else (pre if pre == "> " else " " * len(pre))) + l for i, l in enumerate(text.split("\n")))
    return text


TASK_LEAD = ["- ", "* ", "+ ", "1. ", "2) ", "  - ", "- ", "-  ", "- ", ">", "> - "]
TASK_BOX = ["[ ] ", "[x] ", "[X] ", "[ ]", "[x]", "[ ]  ", "[ ]\t", "[  ] ", "[-] ", "", "", "[ ] [x] "]
TASK_TEXT = ["a", "b c", "*e*", "`c`", "# h", "- n", "> q", "", " ", "[x]: /u", "[l](u)", "a  ", "1. x", "<b>"]


def tasks():
    lines = []
    for _ in range(random.randint(1, 5)):
        lead = random.choice(TASK_LEAD)
        lines.append(lead + random.choice(TASK_BOX) + random.choice(TASK_TEXT))
        if random.random() < 0.3:
            lines.append(random.choice(["  ", "   ", "", "    "]) + random.choice(TASK_BOX + TASK_TEXT))
        if random.random() < 0.25:
            lines.append("")
    return "\n".join(lines) + random.choice(["", "\n"])


FN_LAB = ["a", "b", "c", "UPPER", "a-b_c", "d1", "e f", "", "x\\]y", "z"]
FN_BODY = ["note.", "note with [^{L}] ref", "*emph* note", "`c` n", "<b>h</b>", "",
           "see [^{L}] and [^{L}] twice", "a  ", "note\\]", '[^"]: def-like', "text [^"]
FN_CONT = ["    cont para", "  two space", "lazy line", "", "    - list", "    ```",
           "        code", "\t tab cont", ">    quote cont", "    [^{L}]: nested def"]


def footnotes():
    labs = [random.choice(FN_LAB) for _ in range(random.randint(1, 4))]
    def fill(s):
        while "[^{L}]" in s:
            s = s.replace("[^{L}]", "[^" + random.choice(labs) + "]", 1)
        return s
    lines = []
    for _ in range(random.randint(1, 8)):
        r = random.random()
        if r < 0.35:
            refs = "".join("[^" + random.choice(labs) + "]" for _ in range(random.randint(1, 2)))
            lines.append(random.choice(["text ", "a ", "", "# h ", "- item ", "1. it ", "> q ", "![i", "![a "]) + refs + random.choice(["", " more", "]", "](u)", ".", " [^" + random.choice(labs) + "]"]))
        elif r < 0.65:
            lines.append("[^" + random.choice(labs) + "]: " + fill(random.choice(FN_BODY)))
            for _ in range(random.randint(0, 2)):
                if random.random() < 0.5:
                    lines.append(fill(random.choice(FN_CONT)))
        elif r < 0.8:
            lines.append("")
        else:
            lines.append(random.choice(["# h [^" + random.choice(labs) + "]", "- [ ] t [^" + random.choice(labs) + "]",
                                        "|a|b|\n|-|-|\n|c[^" + random.choice(labs) + "]|d|", "    code [^a]",
                                        "```\n[^a]: not a def\n[^a]\n```", "<div>x</div>", "[x]: /u\n[^x]"]))
    return "\n".join(lines) + random.choice(["", "\n", "\n\nafter"])


def gen(seed, mode):
    random.seed(seed)
    if mode == "task":
        return [tasks() for _ in range(N)]
    if mode == "fn":
        return [footnotes() for _ in range(N)]
    if mode == "tilde":
        return ["".join(random.choice(TILDE_TOK) for _ in range(random.randint(2, 18))) for _ in range(N)]
    if mode == "mix":
        pool = AUTO_TOK + AUTO_TOK + TABLE_TOK
        return ["".join(random.choice(pool) for _ in range(random.randint(3, 30))) for _ in range(N)]
    if mode == "auto":
        return ["".join(random.choice(AUTO_TOK) for _ in range(random.randint(2, 24))) for _ in range(N)]
    if mode == "tok":
        return ["".join(random.choice(TABLE_TOK) for _ in range(random.randint(2, 30))) for _ in range(N)]
    return [structured() for _ in range(N)]


def conv(md, gfm=True):
    try:
        r = subprocess.run([BIN] + (["--gfm"] if gfm else []), input=md.encode(), capture_output=True, timeout=10)
    except subprocess.TimeoutExpired:
        return None
    return r.stdout.decode(errors="replace") if r.returncode == 0 else None


def ref(md, ext=True):
    args = ["cmark-gfm", "--unsafe"] + ([x for e in EXT for x in ("-e", e)] if ext else [])
    return subprocess.run(args, input=md.encode(), capture_output=True).stdout.decode()


def ok(md):
    """agrees with cmark-gfm. inputs where plain fastmd and plain cmark-gfm already
    disagree are skipped: cmark-gfm 0.29 is older than the 0.31.2 spec fastmd
    follows, and that gap is not an extension bug"""
    h = conv(md)
    if h is None:
        return False
    if normalize_html(h) == normalize_html(ref(md)):
        return True
    return normalize_html(conv(md, False)) != normalize_html(ref(md, False))


def strict_ok(md):
    """agrees with cmark-gfm. plain fastmd has `~~` strikethrough that plain cmark-gfm lacks, so the usual skip rule would hide every tilde case; here an input is skipped only when plain cmark 0.31.2 and plain cmark-gfm 0.29 already disagree (the emphasis rules around punctuation and symbols changed between the two specs), which no extension is to blame for"""
    h = conv(md)
    if h is None:
        return False
    if normalize_html(h) == normalize_html(ref(md)):
        return True
    plain = subprocess.run(["cmark", "--unsafe"], input=md.encode(), capture_output=True).stdout.decode()
    return normalize_html(plain) != normalize_html(ref(md, False))


def minimize(md, ok=ok):
    changed = True
    while changed:
        changed = False
        for k in (8, 4, 2, 1):
            i = 0
            while i + k <= len(md):
                t = md[:i] + md[i + k:]
                if t and not ok(t):
                    md, changed = t, True
                else:
                    i += 1
    return md


total_bad = 0
if "autolink" in EXT:
    SETS_EXTRA = [("gfm-autolink", 107, "auto"), ("gfm-autolink2", 108, "auto"), ("gfm-autolink3", 109, "auto"), ("gfm-autolink-mix", 110, "mix"), ("gfm-autolink-mix2", 111, "mix"), ("gfm-tilde", 112, "tilde"), ("gfm-tilde2", 113, "tilde")]
else:
    SETS_EXTRA = []
SETS = [("gfm-tok", 101, "tok"), ("gfm-structured", 102, "str"), ("gfm-structured2", 103, "str"), ("gfm-tasks", 104, "task")]
if "footnotes" in EXT:
    SETS += [("gfm-footnotes", 105, "fn"), ("gfm-footnotes2", 106, "fn")]
SETS += SETS_EXTRA
for name, seed, mode in SETS:
    cases = gen(seed, mode)
    check = strict_ok if mode == "tilde" else ok
    bad = [c for c in cases if not check(c)]
    total_bad += len(bad)
    print(f"{name:18} {N - len(bad):>5}/{N} {100 * (N - len(bad)) / N:6.2f}%", flush=True)
    for md in bad[:MINIMIZE]:
        m = minimize(md, check)
        print(f"    wrong: {m!r}\n      fastmd: {conv(m)!r}\n      cmark-gfm: {ref(m)!r}", flush=True)
print(f"total disagreements: {total_bad}")
