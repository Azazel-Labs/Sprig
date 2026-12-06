"""Self and total time over the perf samples whose stack passes through a function.

Reads `perf script` output on stdin; the first argument is part of the function's name. Shares are of those
samples alone, so time outside the function (a bench's setup, say) doesn't dilute them. Any further arguments
are parts of other functions' names: for each, where its time goes, by the function it called next. A name
starting with `^` shows instead where the time in it comes from, by the nearest two Sprig functions it was
called from (for kernel, allocator and copy functions, whose callers are mostly inlined). The first argument
starting with `=` is the function's whole name instead, so a closure isn't matched by a generic named after it.
A further argument starting with `!` leaves out the samples passing through a function whose whole name it is
(a bench's untimed work, inlined into the function that times it).

    perf script -i perf.data | python3 scripts/within.py 'run::{closure#3}' 'Builder>::element' '^page_fault'
"""

import collections
import sys


def frames(lines):
    """Each sample's stack, innermost first, as function names, with the library its innermost frame is in."""
    stack, lib = [], None
    for line in lines:
        if not line.strip():
            if stack:
                yield stack, lib
            stack, lib = [], None
            continue
        if line[0] in " \t":
            parts = line.strip().split(" ", 1)
            if len(parts) == 2:
                name, _, dso = parts[1].rpartition(" (")
                if not stack:
                    lib = dso.rstrip(")").rsplit("/", 1)[-1]
                stack.append(name.split("+0x")[0])
    if stack:
        yield stack, lib


def main():
    within, focus = sys.argv[1], sys.argv[2:]
    skip = {f[1:] for f in focus if f.startswith("!")}
    focus = [f for f in focus if not f.startswith("!")]
    exact = within.startswith("=")
    if exact:
        within = within[1:]
    own = collections.Counter()
    # Self time with frames perf couldn't name given to the first it could.
    named = collections.Counter()
    total = collections.Counter()
    under = {f: collections.Counter() for f in focus if not f.startswith("^")}
    sources = {f[1:]: collections.Counter() for f in focus if f.startswith("^")}
    samples = 0
    libs = collections.Counter()
    for stack, lib in frames(sys.stdin):
        if not any(within == f if exact else within in f for f in stack):
            continue
        if skip and any(f in skip for f in stack):
            continue
        samples += 1
        own[stack[0]] += 1
        libs[lib] += 1
        known = next((f for f in stack if f != "[unknown]"), "[unknown]")
        named[known if stack[0] != "[unknown]" else f"[unknown] in {known}"] += 1
        for f in set(stack):
            total[f] += 1
        for name, callees in under.items():
            # The innermost frame matching (a recursive function's own work, not its call to itself), and what it
            # called next (itself when the sample is in it).
            at = min((i for i, f in enumerate(stack) if name in f), default=None)
            if at is not None:
                callees["(self)" if at == 0 else stack[at - 1]] += 1
        for name, callers in sources.items():
            at = max((i for i, f in enumerate(stack) if name in f), default=None)
            if at is not None:
                ours = [f for f in stack[at + 1 :] if "sprig" in f][:2]
                callers[" <- ".join(ours) or "(no Sprig caller)"] += 1
    if samples == 0:
        print(f"no samples within {within}")
        return
    print(f"{samples} samples within {within}")
    print()
    print("Self time:")
    for name, n in own.most_common(45):
        print(f"{100 * n / samples:7.2f}%  {name[:160]}")
    print()
    print("Self time by library:")
    for name, n in libs.most_common(12):
        print(f"{100 * n / samples:7.2f}%  {name}")
    print()
    print("Self time, unnamed frames by the first named one:")
    for name, n in named.most_common(30):
        print(f"{100 * n / samples:7.2f}%  {name[:160]}")
    print()
    print("Total time:")
    for name, n in total.most_common(90):
        print(f"{100 * n / samples:7.2f}%  {name[:160]}")
    for name, callees in under.items():
        print()
        print(f"Under {name}, by what it called:")
        for callee, n in callees.most_common(30):
            print(f"{100 * n / samples:7.2f}%  {callee[:160]}")
    for name, callers in sources.items():
        print()
        print(f"Into {name}, from:")
        for caller, n in callers.most_common(30):
            print(f"{100 * n / samples:7.2f}%  {caller[:220]}")


main()
