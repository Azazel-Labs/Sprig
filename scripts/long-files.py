"""Fails when a Rust source file is longer than LIMIT lines.

Files longer than that when the limit came in are listed in `scripts/long-files.txt` with their length then: each
may shrink but not grow, and once one is within the limit its line must go, so the list only gets shorter. A line
starting with `generated` names a file a script writes (a data table), which is exempt.

    python3 scripts/long-files.py           # check
    python3 scripts/long-files.py --update  # lower the listed lengths to what the files are now, drop the short ones
"""

import pathlib
import subprocess
import sys

LIMIT = 1500
ROOT = pathlib.Path(__file__).resolve().parent.parent
LIST = ROOT / "scripts" / "long-files.txt"


def sources():
    """Every Rust file git tracks or would, with its line count."""
    names = subprocess.run(
        ["git", "ls-files", "--cached", "--others", "--exclude-standard", "*.rs"], cwd=ROOT, check=True, capture_output=True, text=True
    ).stdout.split()
    return {name: len((ROOT / name).read_bytes().splitlines()) for name in names if (ROOT / name).exists()}


def listed():
    """The listed files, as (lengths, generated, other lines kept for --update)."""
    lengths, generated, head = {}, set(), []
    for line in LIST.read_text(encoding="utf-8").splitlines():
        words = line.split()
        if not words or line.startswith("#"):
            head.append(line)
        elif words[0] == "generated":
            generated.add(words[1])
            head.append(line)
        else:
            lengths[words[1]] = int(words[0])
    return lengths, generated, head


def main():
    lines = sources()
    lengths, generated, head = listed()
    if "--update" in sys.argv:
        kept = {name: min(n, lines[name]) for name, n in lengths.items() if lines.get(name, 0) > LIMIT}
        body = [f"{n:>5} {name}" for name, n in sorted(kept.items(), key=lambda kv: (-kv[1], kv[0]))]
        LIST.write_text("\n".join(head + body) + "\n", encoding="utf-8", newline="")
        return 0
    problems = []
    for name, n in sorted(lines.items()):
        if name in generated:
            continue
        allowed = lengths.get(name)
        if allowed is None and n > LIMIT:
            problems.append(f"{name}: {n} lines, over the limit of {LIMIT}; split it into modules")
        elif allowed is not None and n > allowed:
            problems.append(f"{name}: {n} lines, more than the {allowed} it's listed at; it may only shrink")
        elif allowed is not None and n <= LIMIT:
            problems.append(f"{name}: {n} lines, within the limit now; run `python3 scripts/long-files.py --update`")
    for name in sorted(set(lengths) - set(lines)):
        problems.append(f"{name}: listed but gone; run `python3 scripts/long-files.py --update`")
    for problem in problems:
        print(problem)
    return 1 if problems else 0


if __name__ == "__main__":
    sys.exit(main())
