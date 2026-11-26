#!/usr/bin/env python3
# usage: codeonly.py dirA dirB   -> exit 0 iff every .rs file has the same code once comments and whitespace are dropped
# string/char/raw-string aware, handles nested block comments, doc comments are comments
import sys, os, glob

def strip(s):
    out = []; i = 0; n = len(s)
    while i < n:
        c = s[i]
        if s.startswith('//', i):
            while i < n and s[i] != '\n': i += 1
        elif s.startswith('/*', i):
            d = 1; i += 2
            while i < n and d:
                if s.startswith('/*', i): d += 1; i += 2
                elif s.startswith('*/', i): d -= 1; i += 2
                else: i += 1
        elif c == 'r' and (s.startswith('r"', i) or s.startswith('r#', i)) and (i == 0 or not (s[i-1].isalnum() or s[i-1] == '_')):
            j = i + 1; h = 0
            while j < n and s[j] == '#': h += 1; j += 1
            if j < n and s[j] == '"':
                end = '"' + '#' * h; k = s.index(end, j + 1) + len(end)
                out.append(s[i:k]); i = k
            else:
                out.append(c); i += 1
        elif c == 'b' and s.startswith('b"', i) or c == '"':
            j = i + (2 if c == 'b' else 1)
            while s[j] != '"':
                j += 2 if s[j] == '\\' else 1
            out.append(s[i:j+1]); i = j + 1
        elif c == "'":
            # char literal vs lifetime
            if i + 2 < n and s[i+1] == '\\':
                j = s.index("'", i + 2 + (1 if s[i+2] == "'" else 0)); out.append(s[i:j+1]); i = j + 1
            elif i + 2 < n and s[i+2] == "'":
                out.append(s[i:i+3]); i += 3
            else:
                # multibyte char literal like '\u{..}' handled above; or a lifetime
                m = i + 1
                while m < n and (s[m].isalnum() or s[m] == '_'): m += 1
                if m < n and s[m] == "'" and m - i <= 5 and not s[i+1].isalpha() == False and m > i + 1 and any(ord(ch) > 127 for ch in s[i+1:m]):
                    out.append(s[i:m+1]); i = m + 1
                else:
                    out.append(c); i += 1
        else:
            out.append(c); i += 1
    return ''.join(''.join(out).split())

a, b = sys.argv[1], sys.argv[2]
bad = 0
fa = sorted(os.path.relpath(p, a) for p in glob.glob(a + '/**/*.rs', recursive=True) if '/target/' not in p)
fb = sorted(os.path.relpath(p, b) for p in glob.glob(b + '/**/*.rs', recursive=True) if '/target/' not in p)
if fa != fb: print('file sets differ', set(fa) ^ set(fb)); sys.exit(1)
for f in fa:
    x, y = strip(open(os.path.join(a, f)).read()), strip(open(os.path.join(b, f)).read())
    if x != y:
        bad += 1
        k = next((i for i, (p, q) in enumerate(zip(x, y)) if p != q), min(len(x), len(y)))
        print('CODE DIFFERS', f, 'near:', x[max(0, k-40):k+40], '|', y[max(0, k-40):k+40])
print('files', len(fa), 'code differs in', bad)
sys.exit(1 if bad else 0)
