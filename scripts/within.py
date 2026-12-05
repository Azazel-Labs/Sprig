"""Self and total time over the perf samples whose stack passes through a function.

Reads `perf script` output on stdin; the argument is part of the function's name. Shares are of those samples
alone, so time outside the function (a bench's setup, say) doesn't dilute them.

    perf script -i perf.data | python3 scripts/within.py 'run::{closure#3}'
"""

import collections
import sys


def frames(lines):
    """Each sample's stack, innermost first, as function names."""
    stack = []
    for line in lines:
        if not line.strip():
            if stack:
                yield stack
            stack = []
            continue
        if line[0] in " \t":
            parts = line.strip().split(" ", 1)
            if len(parts) == 2:
                name = parts[1].rsplit(" (", 1)[0].split("+0x")[0]
                stack.append(name)
    if stack:
        yield stack


def main():
    within = sys.argv[1]
    own = collections.Counter()
    total = collections.Counter()
    samples = 0
    for stack in frames(sys.stdin):
        if not any(within in f for f in stack):
            continue
        samples += 1
        own[stack[0]] += 1
        for f in set(stack):
            total[f] += 1
    if samples == 0:
        print(f"no samples within {within}")
        return
    print(f"{samples} samples within {within}")
    print()
    print("Self time:")
    for name, n in own.most_common(45):
        print(f"{100 * n / samples:7.2f}%  {name[:160]}")
    print()
    print("Total time:")
    for name, n in total.most_common(90):
        print(f"{100 * n / samples:7.2f}%  {name[:160]}")


main()
