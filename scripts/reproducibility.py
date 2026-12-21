#!/usr/bin/env python3
"""Verify independent stage0->stage1 bootstraps match apart from embedded
object names, and that stale .vobj sidecars do not change emitted binaries."""
import os
import re
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SOURCE = ROOT / "compiler" / "src" / "main.vc"
OBJ_NAME = re.compile(rb"vice-[0-9]+-[0-9]+\.o")


def normalize(data):
    matches = list(OBJ_NAME.finditer(data))
    if not matches:
        sys.exit("reproducibility: no embedded object name found")
    normalized = OBJ_NAME.sub(lambda m: re.sub(rb"[0-9]", b"0", m.group(0)), data)
    return normalized, len(matches)


def build(exe, source, output, env=None):
    subprocess.run([str(exe), "build", str(source), "-o", str(output)], cwd=ROOT, env=env, check=True)


def main():
    stage0 = Path(sys.argv[1] if len(sys.argv) > 1 else os.environ.get("STAGE0", ROOT / "target/release/vice"))
    if not stage0.is_absolute():
        stage0 = (ROOT / stage0).resolve()
    if not os.access(stage0, os.X_OK):
        sys.exit(f"reproducibility: stage0 not executable: {stage0}")
    with tempfile.TemporaryDirectory(prefix="repro-", dir=ROOT / "build") as tmp:
        tmp = Path(tmp)
        env_a = dict(os.environ, TMPDIR=str(tmp / "tmp-a"))
        env_b = dict(os.environ, TMPDIR=str(tmp / "tmp-b"))
        (tmp / "tmp-a").mkdir()
        (tmp / "tmp-b").mkdir()
        a = tmp / "stage1-a"
        b = tmp / "stage1-b"
        build(stage0, SOURCE, a, env_a)
        build(stage0, SOURCE, b, env_b)
        norm_a, count_a = normalize(a.read_bytes())
        norm_b, count_b = normalize(b.read_bytes())
        if norm_a != norm_b or count_a != count_b:
            sys.exit("reproducibility: independent compiler binaries differ beyond embedded object names")
        sample = tmp / "sample.vc"
        sample.write_text("fn main() { print(7100 + 42); }\n")
        out_a = tmp / "sample-a"
        out_b = tmp / "sample-b"
        build(a, sample, out_a, env_a)
        build(b, sample, out_b, env_b)
        run_a = subprocess.run([str(out_a)], capture_output=True, text=True, check=True).stdout
        run_b = subprocess.run([str(out_b)], capture_output=True, text=True, check=True).stdout
        if run_a != "7142\n" or run_a != run_b:
            sys.exit("reproducibility: independent compiled programs differ at runtime")
        norm_out_a, _ = normalize(out_a.read_bytes())
        norm_out_b, _ = normalize(out_b.read_bytes())
        if norm_out_a != norm_out_b:
            sys.exit("reproducibility: independent compiled programs differ beyond embedded object names")
        # Stale sidecar caches beside the input and output must not affect output.
        for stale in [Path(str(sample) + ".vobj"), Path(str(out_a) + ".vobj"), tmp / "vice-obj.vobj"]:
            stale.write_text("stale cache")
        out_stale = tmp / "sample-stale"
        build(a, sample, out_stale, env_a)
        norm_stale, _ = normalize(out_stale.read_bytes())
        if norm_stale != norm_out_a:
            sys.exit("reproducibility: stale sidecar cache changed compiled output")
        run_stale = subprocess.run([str(out_stale)], capture_output=True, text=True, check=True).stdout
        if run_stale != run_a:
            sys.exit("reproducibility: stale sidecar program output differs")
    print(
        f"reproducibility: independent bootstraps match after normalizing "
        f"{count_a} embedded object name(s); stale sidecars ignored"
    )


if __name__ == "__main__":
    main()
