#!/usr/bin/env python3
"""Generate deterministic valid programs, compute expected output independently,
and compare against the active compiler. Failing programs keep their seed and
are dumped under build/reports/property-failures/ for minimization."""
import argparse
import os
import random
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]


def wrap(v):
    return ((v + (1 << 63)) % (1 << 64)) - (1 << 63)


def ensure_compiler():
    vice = os.environ.get("VICE", "")
    if vice:
        if not os.access(vice, os.X_OK):
            sys.exit(f"property: VICE not executable: {vice}")
        return vice
    path = ROOT / "build" / "vice"
    if path.exists():
        return str(path)
    subprocess.run(["cargo", "build", "--release", "--offline", "--quiet"], cwd=ROOT, check=True)
    (ROOT / "build").mkdir(exist_ok=True)
    subprocess.run(
        [str(ROOT / "target/release/vice"), "build", "compiler/src/main.vc", "-o", str(path)],
        cwd=ROOT, check=True,
    )
    return str(path)


def generate(seed):
    rng = random.Random(seed)
    c0 = rng.randint(1, 40)
    c1 = rng.randint(1, 40)
    k1 = rng.randint(1, 9)
    k2 = rng.randint(1, 5)
    d1 = rng.randint(1, 17)
    d2 = rng.randint(1, 13)
    t = rng.randint(10, 200)
    iters = 200
    a, b = c0, c1
    for _ in range(iters):
        a = wrap(a * k1 + d1)
        b = wrap(b + a)
        if a > t:
            a = wrap(a - d2)
        else:
            b = wrap(b * k2 + d1)
    source = f"""fn main() {{
    var a: i64 = {c0};
    var b: i64 = {c1};
    var i = 0;
    while (i < {iters}) {{
        a = a * {k1} + {d1};
        b = b + a;
        if (a > {t}) {{
            a = a - {d2};
        }} else {{
            b = b * {k2} + {d1};
        }}
        i = i + 1;
    }}
    print(a);
    print(b);
}}
"""
    return source, f"{a}\n{b}\n"


def main():
    parser = argparse.ArgumentParser(description=__doc__, allow_abbrev=False)
    parser.add_argument("--seed", type=int, help="run one seed to reproduce a failure")
    parser.add_argument("--count", type=int, default=25, help="number of generated seeds")
    args = parser.parse_args()
    vice = ensure_compiler()
    seeds = [args.seed] if args.seed is not None else list(range(args.count))
    work_parent = ROOT / "build" / "experiments"
    work_parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="property-", dir=work_parent) as tmp:
        for seed in seeds:
            source, expected = generate(seed)
            path = Path(tmp) / f"seed_{seed}.vc"
            path.write_text(source)
            result = subprocess.run(
                [vice, "run", str(path)],
                cwd=ROOT, capture_output=True, text=True,
            )
            if result.returncode != 0 or result.stdout != expected or result.stderr:
                target = ROOT / "build" / "reports" / "property-failures"
                target.mkdir(parents=True, exist_ok=True)
                dump = target / f"seed_{seed}.vc"
                dump.write_text(source)
                print(
                    f"property: seed {seed} failed: rc={result.returncode} "
                    f"expected={expected!r} got={result.stdout!r} err={result.stderr!r}\n"
                    f"saved {dump.relative_to(ROOT)}",
                    file=sys.stderr,
                )
                sys.exit(1)
    print(f"property: {len(seeds)} generated programs matched independent results")


if __name__ == "__main__":
    main()
