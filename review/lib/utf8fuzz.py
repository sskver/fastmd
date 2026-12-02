"""tab and non-ASCII fuzz: the output of every input must be valid UTF-8 and the process must not crash.

usage: utf8fuzz.py <fastmd-binary>   env: FUZZ_N=15000 FUZZ_SEEDS=99,100
Tabs, partial tab columns and multibyte characters are where a block offset can land inside a
character, which is undefined behaviour once it reaches an unchecked str conversion.
"""
import os
import random
import subprocess
import sys

VOCAB = ["\t", " ", "  ", "   ", "    ", "> ", ">", "- ", "+ ", "1. ", "* ", "10. ", "é", "x", "a", "　",
         "```", "~~~", "<div>", "<!--", "-->", "[^1]: ", "[^1]", "|a|b|", "---|---", "- [ ] ", "[a]: /u", "# ", "==="]


def gen(rng):
    lines = []
    for _ in range(rng.randint(2, 8)):
        lines.append("".join(rng.choice(VOCAB) for _ in range(rng.randint(1, 6))))
    return "\n".join(lines) + "\n"


def main():
    binary = sys.argv[1]
    n = int(os.environ.get("FUZZ_N", "15000"))
    seeds = [int(s) for s in os.environ.get("FUZZ_SEEDS", "99,100").split(",")]
    bad = 0
    for seed in seeds:
        rng = random.Random(seed)
        for _ in range(n):
            src = gen(rng).encode()
            for flags in ([], ["--gfm"], ["--safe"]):
                r = subprocess.run([binary] + flags, input=src, capture_output=True)
                why = None
                if r.returncode != 0:
                    why = "crash"
                else:
                    try:
                        r.stdout.decode("utf-8")
                    except UnicodeDecodeError:
                        why = "invalid utf-8"
                if why:
                    bad += 1
                    if bad <= 10:
                        print(f"FAIL {why} flags={flags} input={src!r}")
    print(f"utf8fuzz: {len(seeds) * n} inputs x 3 modes, {bad} failures")
    sys.exit(1 if bad else 0)


main()
