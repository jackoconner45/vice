#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
[[ -x build/vice ]] || { echo 'build/vice is required; run ./dev build first' >&2; exit 1; }
python3 - <<'PY'
from pathlib import Path
import re
import sys
from urllib.parse import unquote, urlsplit

files = [Path('README.md'), Path('vice.md'), Path('AGENTS.md'), *Path('docs').rglob('*.md')]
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
python3 - <<'PY'
from pathlib import Path
import os
import re
import subprocess
import sys
import tempfile

readme = Path('README.md').read_text()
examples = re.findall(r'^```vice\s*\n(.*?)^```\s*$', readme, re.M | re.S)
programs = [example for example in examples if re.search(r'\bfn\s+main\s*\(', example)]
if not programs:
    sys.exit('README.md: no standalone Vice programs found')
env = dict(os.environ, VICE_LIBS=str(Path('libs').resolve()))
with tempfile.TemporaryDirectory(dir='build') as temp:
    for index, program in enumerate(programs, 1):
        path = Path(temp) / f'readme-{index}.vc'
        path.write_text(program)
        print(f'Checking README.md example {index}', flush=True)
        subprocess.run(['build/vice', 'check', str(path)], env=env, check=True)
PY
