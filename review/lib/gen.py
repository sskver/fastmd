# Fuzz input generators from the review. Each generator must stay byte-for-byte
# compatible with the review's runs: same token lists, same random call order,
# so a seed produces the same 4000 inputs the review measured.
import random

BLOCK_TOK = ["a", "b ", "foo", "bar baz", " ", "  ", "\t", "\n", "\n\n", "*", "**", "_", "__", "`", "``", "[", "]", "(", ")", "![", "<", ">", "\\", "&amp;", "&", "#", "# ", "## ", "> ", "- ", "* ", "+ ", "1. ", "2) ", "    ", "---", "***", "===", "```", "~~~", "<div>", "</div>", "<span>", "<!-- x -->", "\"", "'", "[x]: /u", "[x]", "http://e.com", "<http://e.com>", "a@b.c", "é", "ß", " ", "\x01", "\r\n", "|", "~~", "1.", "  - ", "   > ", "<b>", "</b>", "-", "=", ":", "\\\n", "  \n"]

INLINE_TOK = ["*", "**", "***", "_", "__", "a", "b", " ", "[", "]", "](u)", "](u \"t\")", "![", "`", "``", "\\", "!", ".", "(", ")", "<b>", "</b>", "<http://x>", "[r]", "\n", "é", "&amp;", "*a*", "_a_"]

DEFS_TOK = ["- ", "  ", "[x]: /u", "[y]: /v \"t\"", "[x]", "[y]", "\n", "\n\n", "a", "1. ", "> ", "    ", "* ", "\t", "\x01", "b ", "  - ", "   ", "[x]:", "/w", "\"t\"", "<!-- c -->", "*e*"]

HTML_TOK = ["<!--", "-->", "<!-->", "<!--->", "<![CDATA[", "]]>", "<?", "?>", "<!X ", "<!x>", ">", "<b>", "</b>", "a ", "\n", "\n\n", "*", "_", "[", "](u)", "`", "\\", "> ", "- ", "<a href='", "'>", "\x01"]

FWD_TOK = ["<!-- c -->", "<!--", "-->", "<div>", "</div>", "<script>x</script>", "<?", "?>", "<![CDATA[", "]]>", "<!DOCTYPE x>", "```", "~~~", "> ", "- ", "* ", "1. ", "\t", "  ", "    ", "[d]: /u", "[e]: /v 't'", "text", "\n", "\n", "\n\n", "<span>", "<pre>", "</pre>"]

SAFE_TOK = ["[a](javascript:x)", "[b](JAVASCRIPT:x)", "[c](vbscript:x)", "[d](file:///x)", "[e](data:text/html,x)", "[f](data:image/png,x)", "[g](DATA:image/GIF,x)", "[h](data:image/svg+xml,x)", "![i](javascript:x)", "![j](data:image/jpeg,x)", "![k](data:image/webp,x)", "[l](&#106;avascript:x)", "[m](java&#x73;cript:x)", "[n](<javascript:x>)", "[o](/javascript:x)", "[p](http://x)", "[q](javascript:x \"t\")", "[r]", "[r]: javascript:x", "[s]: data:text/html,y", "[s]", "<javascript:x>", "<data:text/html,x>", "<file:///x>", "<http://x>", "<a@b.c>", "<b>", "</b>", "<!-- c -->", "<div>", "</div>", "<script>", "\n", "\n\n", " ", "text ", "> ", "- ", "1. ", "*", "`", "`<b>`", "![", "](u)", "<?x?>", "<![CDATA[", "]]>"]

# (name, seed, mode) - the sets the review reported
SETS = [("seed1-all", 1, "all"), ("seed2-noctl", 2, "noctl"), ("seed3-clean", 3, "clean"),
        ("seed7-clean", 7, "clean"), ("seed8-clean", 8, "clean"), ("seed11-inline", 11, "inline"),
        ("seed12-inline", 12, "inline"), ("seed13-inline-nohtml", 13, "inline_nohtml"),
        ("seed31-defs", 31, "defs"), ("seed51-html", 51, "html"), ("seed71-fwd", 71, "fwd"),
        ("seed91-safe", 91, "safe")]


import os as _os
for _e in [x for x in _os.environ.get("FUZZ_EXTRA", "").split(",") if x]:
    _n, _s, _m = _e.split(":")
    SETS.append((_n, int(_s), _m))


def generate(seed, mode, n=4000):
    random.seed(seed)
    if mode in ("all", "noctl", "clean"):
        cases = ["".join(random.choice(BLOCK_TOK) for _ in range(random.randint(1, 25))) for _ in range(n)]
        if mode == "clean":
            cases = [c.replace("\x01", "x").replace("~", "x").replace("é", "e").replace("ß", "s").replace(" ", " ") for c in cases]
        if mode == "noctl":
            cases = [c.replace("\x01", "x") for c in cases]
        return cases
    if mode in ("inline", "inline_nohtml"):
        tok = INLINE_TOK if mode == "inline" else [t for t in INLINE_TOK if t not in ("<b>", "</b>")]
        return ["".join(random.choice(tok) for _ in range(random.randint(3, 40))) + "\n\n[r]: /ref\n" for _ in range(n)]
    if mode == "defs":
        return ["".join(random.choice(DEFS_TOK) for _ in range(random.randint(3, 30))) + "\n\n[x] [y]\n" for _ in range(n)]
    if mode == "html":
        return ["".join(random.choice(HTML_TOK) for _ in range(random.randint(2, 24))) for _ in range(n)]
    if mode == "safe":
        return ["".join(random.choice(SAFE_TOK) for _ in range(random.randint(2, 14))) for _ in range(n)]
    if mode == "fwd":
        return ["See [d] and [e].\n\n" + "".join(random.choice(FWD_TOK) for _ in range(random.randint(2, 20))) + "\n" for _ in range(n)]
    raise ValueError(mode)
