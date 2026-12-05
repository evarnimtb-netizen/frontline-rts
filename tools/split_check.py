#!/usr/bin/env python3
"""S20 (docs/slices/S20-file-split.md 6): checks that a file split is a pure move.

    python3 -I tools/split_check.py MANIFEST [--verbose]

The manifest (TOML) names the old file at a base commit, the old line ranges
each new file takes, the old lines dropped, the names that may gain
`pub(super)` and any extra changed files. Exit 0 when every check holds:

1. coverage: every non-blank old line is in exactly one part or in `drop`;
2. tokens: each new file's tokens, after its declared new lines and the
   allowed `pub(super)` are removed, equal `open` + part + `close` tokens of
   its parts in manifest order (indentation, line breaks and a trailing comma
   before a closing bracket are ignored, so rustfmt and de-indenting pass);
3. visibility: every `pub(super)` precedes a fn, const, field or method whose
   name is in `pub_super`; every `pub_super` entry is used;
4. inventory: the files of the old file's directory module equal the
   manifest's children, and `git diff --name-only BASE` has nothing outside
   the manifest's files plus `extra`.
"""

import fnmatch
import re
import subprocess
import sys
import tomllib
from pathlib import Path

TOKEN = re.compile(r'//[^\n]*|"(?:\\.|[^"\\])*"|\w+|\S')
DECLARED = [
    re.compile(r"^\s*(pub(\(crate\))?\s+)?mod\s+\w+;$"),
    re.compile(r"^\s*(pub(\(crate\))?\s+)?use\s+self::\w+::\*;$"),
]
CFG_TEST = re.compile(r"^\s*#\[cfg\(test\)\]$")
PATH_ATTR = re.compile(r'^\s*#\[path\s*=\s*"[^"]*"\]$')
MOD_DECL = re.compile(r"^\s*(#\[[^\]]*\]\s*)*mod\s+\w+;$")
USE_SUPER = "use super::*;"


def tokens(lines, first_line=1, numbers=None):
    """(token, line) pairs over the joined lines; a comment is one token,
    its text trimmed. `numbers` gives each line's number (default: from
    `first_line` on)."""
    if numbers is None:
        numbers = list(range(first_line, first_line + len(lines)))
    text = "\n".join(lines)
    starts = [0]
    for i, ch in enumerate(text):
        if ch == "\n":
            starts.append(i + 1)
    out = []
    li = 0
    for m in TOKEN.finditer(text):
        while li + 1 < len(starts) and starts[li + 1] <= m.start():
            li += 1
        t = m.group(0)
        if t.startswith("//"):
            t = "//" + t[2:].strip()
        out.append((t, numbers[li]))
    # rustfmt adds or removes a trailing comma when it re-wraps.
    return [p for i, p in enumerate(out) if not (p[0] == "," and i + 1 < len(out) and out[i + 1][0] in ")]}")]


def strip_declared(lines, is_facade, keep_use_super):
    """New file lines -> (kept (text, lineno) list); declared lines removed."""
    kept = []
    i = 0
    n = len(lines)
    if not is_facade:
        # A child's leading `//!` lines (and blank lines among them).
        while i < n and (lines[i].lstrip().startswith("//!") or not lines[i].strip()):
            i += 1
        j = i
        while j < n and not lines[j].strip():
            j += 1
        if not keep_use_super and j < n and lines[j].strip() == USE_SUPER:
            i = j + 1
    while i < n:
        s = lines[i]
        if any(r.match(s) for r in DECLARED):
            i += 1
            continue
        if CFG_TEST.match(s) or PATH_ATTR.match(s):
            # Only when it (with other such attributes) sits right before a `mod x;`.
            j = i
            while j < n and (CFG_TEST.match(lines[j]) or PATH_ATTR.match(lines[j])):
                j += 1
            if j < n and MOD_DECL.match(lines[j]):
                i = j + 1
                continue
        kept.append((s, i + 1))
        i += 1
    return kept


def pub_super_pass(toks, allowed, path, used, errors):
    """Removes allowed `pub ( super )` tokens; reports the others."""
    out = []
    i = 0
    while i < len(toks):
        if [t for t, _ in toks[i : i + 4]] == ["pub", "(", "super", ")"]:
            line = toks[i][1]
            rest = [t for t, _ in toks[i + 4 : i + 12]]
            name = None
            if rest[:1] in (["fn"], ["const"]) and len(rest) > 1:
                name = rest[1]
            elif len(rest) > 1 and rest[1] == ":":
                name = rest[0]
            if name is None or not any(a == name or a.endswith("." + name) for a in allowed):
                errors.append(f"{path}:{line}: pub(super) on {' '.join(rest[:3])!r} not in pub_super")
            else:
                for a in allowed:
                    if a == name or a.endswith("." + name):
                        used.add(a)
            i += 4
            continue
        out.append(toks[i])
        i += 1
    return out


def main():
    args = [a for a in sys.argv[1:] if not a.startswith("--")]
    verbose = "--verbose" in sys.argv[1:]
    if len(args) != 1:
        print(__doc__.strip().splitlines()[2].strip())
        return 2
    root = Path(subprocess.run(["git", "rev-parse", "--show-toplevel"], capture_output=True, text=True, check=True).stdout.strip())
    man = tomllib.loads(Path(args[0]).read_text())
    base, old_path = man["base"], man["old"]
    old = subprocess.run(["git", "show", f"{base}:{old_path}"], cwd=root, capture_output=True, text=True, check=True).stdout
    old_lines = old.split("\n")
    if old_lines and old_lines[-1] == "":
        old_lines.pop()
    errors = []

    # 1. Coverage.
    owner = {}
    for ln in man.get("drop", []):
        owner.setdefault(ln, []).append("drop")
    for k, part in enumerate(man["part"]):
        a, b = part["lines"]
        for ln in range(a, b + 1):
            owner.setdefault(ln, []).append(f"part {k} ({part['to']})")
    for ln, text in enumerate(old_lines, 1):
        got = owner.get(ln, [])
        if len(got) > 1:
            errors.append(f"coverage: old line {ln} in {', '.join(got)}")
        elif not got and text.strip():
            errors.append(f"coverage: old line {ln} not carried: {text.strip()[:60]!r}")
    for ln in owner:
        if ln < 1 or ln > len(old_lines):
            errors.append(f"coverage: old line {ln} out of range (1..{len(old_lines)})")

    # 2-5. Tokens per new file.
    allowed = man.get("pub_super", [])
    used = set()
    files = []
    for part in man["part"]:
        if part["to"] not in files:
            files.append(part["to"])
    for f in files:
        expect = []
        for part in man["part"]:
            if part["to"] != f:
                continue
            a, b = part["lines"]
            if "open" in part:
                expect += [(t, f"declared open of {f}") for t, _ in tokens(part["open"].split("\n"))]
            expect += [(t, f"old {ln}") for t, ln in tokens(old_lines[a - 1 : b], a)]
            if "close" in part:
                expect += [(t, f"declared close of {f}") for t, _ in tokens(part["close"].split("\n"))]
        p = root / f
        if not p.exists():
            errors.append(f"{f}: missing")
            continue
        new_lines = p.read_text().split("\n")
        is_facade = f == old_path
        head = [t for t, _ in tokens([USE_SUPER])]
        keep = [t for t, _ in expect[: len(head)]] == head
        kept = strip_declared(new_lines, is_facade, keep)
        got = tokens([t for t, _ in kept], numbers=[ln for _, ln in kept])
        got = pub_super_pass(got, allowed, f, used, errors)
        n = min(len(got), len(expect))
        bad = next((i for i in range(n) if got[i][0] != expect[i][0]), None)
        if bad is None and len(got) != len(expect):
            bad = n
        if bad is not None:
            g = got[bad] if bad < len(got) else ("<end>", len(new_lines))
            e = expect[bad] if bad < len(expect) else ("<end>", "end")
            errors.append(f"{f}:{g[1]}: token {bad}: new {g[0]!r} != {e[0]!r} ({e[1]})")
        elif verbose:
            print(f"{f}: {len(got)} tokens equal")
    for a in allowed:
        if a not in used:
            errors.append(f"pub_super: {a!r} unused")

    # 6. Inventory.
    dir_mod = Path(old_path).with_suffix("")
    on_disk = {str(p.relative_to(root)) for p in (root / dir_mod).glob("**/*") if p.is_file()}
    children = {f for f in files if f != old_path}
    for f in sorted(on_disk - children):
        errors.append(f"inventory: {f} not in the manifest")
    for f in sorted(children - on_disk):
        errors.append(f"inventory: {f} in the manifest, not on disk")
    diff = subprocess.run(["git", "diff", "--name-only", base], cwd=root, capture_output=True, text=True, check=True).stdout.split()
    untracked = subprocess.run(["git", "ls-files", "--others", "--exclude-standard"], cwd=root, capture_output=True, text=True, check=True).stdout.split()
    known = set(files)
    extra = man.get("extra", [])
    for f in sorted(set(diff) | set(untracked)):
        if f not in known and not any(fnmatch.fnmatchcase(f, x) for x in extra):
            errors.append(f"inventory: {f} changed against {base}, not in the manifest")

    for e in errors:
        print(e)
    print(f"split_check {args[0]}: {len(files)} files, {len(man['part'])} parts, "
          f"{len(used)} pub(super), {len(errors)} problem(s)")
    return 1 if errors else 0


if __name__ == "__main__":
    sys.exit(main())
