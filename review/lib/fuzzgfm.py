# Differential fuzz of the GFM extensions against cmark-gfm.
# Usage: python3 -I review/lib/fuzzgfm.py <binary>
# Env: FUZZ_N (inputs per set, default 4000), FUZZ_MIN (failures to minimize, default 5), GFM_EXT (extensions, default "table")
import os, random, subprocess, sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from norm import normalize_html

BIN = sys.argv[1]
N = int(os.environ.get("FUZZ_N", "4000"))
MINIMIZE = int(os.environ.get("FUZZ_MIN", "5"))
EXT = [e for e in os.environ.get("GFM_EXT", "table,tasklist").split(",") if e]

# no tildes: cmark-gfm's strikethrough is an extension fastmd always applies its own way
TABLE_TOK = ["|", "|", "|", "-", "--", "---", ":", ":-", "-:", ":-:", " ", " ", "  ", "\t", "\n", "\n", "\n", "\n\n",
             "a", "b", "foo", "x y", "1", "\\|", "\\", "`", "`a|b`", "*", "**", "_", "[x]", "[x]: /u", "<b>", "&amp;",
             "> ", "- ", "* ", "1. ", "2. ", "# ", "    ", "```", "<div>", "<span>", "===", "***", "  - ", "   > ",
             "- [ ] ", "- [x] ", "[ ] ", "[x] ", "[X] ", "1. [ ] ", "[ ]", "[x]"]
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


def gen(seed, mode):
    random.seed(seed)
    if mode == "task":
        return [tasks() for _ in range(N)]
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


def minimize(md):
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
for name, seed, mode in [("gfm-tok", 101, "tok"), ("gfm-structured", 102, "str"), ("gfm-structured2", 103, "str"), ("gfm-tasks", 104, "task")]:
    cases = gen(seed, mode)
    bad = [c for c in cases if not ok(c)]
    total_bad += len(bad)
    print(f"{name:18} {N - len(bad):>5}/{N} {100 * (N - len(bad)) / N:6.2f}%", flush=True)
    for md in bad[:MINIMIZE]:
        m = minimize(md)
        print(f"    wrong: {m!r}\n      fastmd: {conv(m)!r}\n      cmark-gfm: {ref(m)!r}", flush=True)
print(f"total disagreements: {total_bad}")
