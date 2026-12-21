#!/usr/bin/env python3
"""Reject encoded instruction templates in stage1 compiler sources."""
import re
import sys
from pathlib import Path

PATTERN = re.compile(r'\.(?:ascii|short|long|byte)\b')

def main():
    bad = []
    for path in sorted(Path('stage1/src').glob('*.vc')):
        text = path.read_text()
        for match in PATTERN.finditer(text):
            line = text.count('\n', 0, match.start()) + 1
            bad.append(f'{path}:{line}: encoded directive `{match.group(0)}`')
    if bad:
        sys.exit('\n'.join(bad))
    print('check_asm: readable assembly sources ok')

if __name__ == '__main__':
    main()
