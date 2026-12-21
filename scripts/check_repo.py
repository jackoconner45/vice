#!/usr/bin/env python3
"""Check repository contents and working tree cleanliness from a clean checkout."""
import os
from pathlib import Path
import subprocess
import sys

ROOT_FILES = {
    ".gitignore", "AGENTS.md", "Cargo.lock", "Cargo.toml", "README.md",
    "CHANGELOG.md", "ROADMAP.md", "dev", "hello.vc",
}


def git_paths(*args):
    output = subprocess.check_output(["git", *args, "-z"])
    return {os.fsdecode(name) for name in output.split(b"\0") if name}


def main():
    errors = []
    ignored = git_paths("ls-files", "--cached", "--ignored", "--exclude-per-directory=.gitignore")
    for name in sorted(git_paths("ls-files")):
        path = Path(name)
        if name in ignored:
            errors.append(f"tracked ignored file: {name!r}")
        elif "/" not in name and name not in ROOT_FILES:
            errors.append(f"unexpected root file: {name!r}")
        elif not path.is_symlink() and path.is_file():
            with path.open("rb") as source:
                header = source.read(8192)
            if header.startswith(b"\x7fELF") or (b"\0" in header and not name.startswith("tests/fixtures/")):
                errors.append(f"tracked binary: {name!r}")

    changes = git_paths("status", "--porcelain=v1", "--no-renames", "--untracked-files=all")
    changes.discard("?? maintainablity.md")  # Temporary local migration plan.
    errors.extend(f"working tree changed: {change!r}" for change in sorted(changes))
    for error in errors:
        print(error, file=sys.stderr)
    return int(bool(errors))


if __name__ == "__main__":
    sys.exit(main())
