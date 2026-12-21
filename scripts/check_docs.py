#!/usr/bin/env python3
"""Check repository links and run complete Vice examples in temporary directories."""
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile
from urllib.parse import unquote, urlsplit

FENCE = re.compile(r'^```([^\n]*)\n(.*?)^```[ \t]*$', re.M | re.S)
LINK = re.compile(r'\[[^\]\n]+\]\(([^\s)]+)(?:\s+[^)]*)?\)')


def headings(text):
    titles = re.findall(r'^#{1,6}\s+(.+)$', text, re.M)
    return {re.sub(r'[^\w -]', '', title.lower()).replace(' ', '-') for title in titles}


def check_links(documents):
    anchors = {path.resolve(): headings(text) for path, text in documents.items()}
    errors = []
    for page, text in documents.items():
        for target in LINK.findall(text):
            url = urlsplit(target.strip('<>'))
            if url.scheme or url.netloc:
                continue
            path = page.parent / unquote(url.path) if url.path else page
            if not path.exists():
                errors.append(f'{page}: missing link target {target}')
            elif url.fragment and path.suffix == '.md':
                if unquote(url.fragment) not in anchors.get(path.resolve(), set()):
                    errors.append(f'{page}: missing heading {target}')
    if errors:
        sys.exit('\n'.join(errors))


def run_example(page, line, code):
    compiler = Path('build/vice').resolve()
    env = dict(os.environ, VICE_LIBS=str(Path('libs').resolve()))
    with tempfile.TemporaryDirectory(dir='build') as temp:
        (Path(temp) / 'main.vc').write_text(code)
        try:
            subprocess.run([compiler, 'run', 'main.vc'], cwd=temp, env=env, check=True,
                           stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, timeout=30)
        except (subprocess.CalledProcessError, subprocess.TimeoutExpired) as error:
            sys.exit(f'{page}:{line}: Vice example failed: {error}')


def main():
    if not os.access('build/vice', os.X_OK):
        sys.exit('Run ./dev build before checking documentation')
    files = subprocess.check_output(['git', 'ls-files', '-z', '*.md']).split(b'\0')
    documents = {}
    examples = []
    for name in filter(None, files):
        page = Path(os.fsdecode(name))
        text = page.read_text()
        documents[page] = FENCE.sub('', text)
        if re.search(r'^```vice[ \t]*$', documents[page], re.M):
            sys.exit(f'{page}: unclosed Vice example')
        for block in FENCE.finditer(text):
            if block[1].strip() == 'vice':
                examples.append((page, text.count('\n', 0, block.start()) + 1, block[2]))
    check_links(documents)
    if not any(page == Path('README.md') for page, _, _ in examples):
        sys.exit('README.md: expected a runnable Vice example')
    for example in examples:
        run_example(*example)
    print(f'Docs: checked links in {len(documents)} files and ran {len(examples)} Vice examples')


if __name__ == '__main__':
    main()
