#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
[[ -x build/vice ]] || { echo 'build/vice is required; run ./dev build first' >&2; exit 1; }
python3 - <<'PY'
from pathlib import Path
import re
import sys
from urllib.parse import unquote, urlsplit

files = [Path('README.md'), Path('AGENTS.md'), *Path('docs').rglob('*.md')]
errors = []
for file in files:
    text = file.read_text()
    text = re.sub(r'```.*?```', '', text, flags=re.S)
    for target in re.findall(r'(?<!!)\[[^\]]+\]\(([^\s)]+)(?:\s+[^)]*)?\)', text):
        url = urlsplit(target.strip('<>'))
        if url.scheme or url.netloc or not url.path:
            continue
        path = file.parent / unquote(url.path)
        if not path.exists():
            errors.append(f'{file}: missing link target {target}')
if errors:
    print('\n'.join(errors), file=sys.stderr)
    sys.exit(1)
print('Documentation links OK')
PY
