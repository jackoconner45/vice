#!/usr/bin/env python3
"""Validate compiler module imports, reachability and acyclicity."""
import re
import sys
from collections import deque
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent / 'compiler' / 'src'
KEYS = ('fn ', 'struct ', 'enum ', 'trait ')
IMPORT = re.compile(r'^use ([a-z0-9_]+)::\{([^}]*)\};\s*$', re.M)
NAME = re.compile(r'^(?:fn|struct|enum|trait)\s+([A-Za-z_][A-Za-z0-9_]*)')


def main():
    exports = {}
    imports = {}
    for path in sorted(ROOT.glob('*.vc')):
        mod = path.stem
        text = path.read_text()
        exports[mod] = set()
        for line in text.splitlines():
            match = NAME.match(line)
            if match:
                exports[mod].add(match.group(1))
        imports[mod] = {}
        for match in IMPORT.finditer(text):
            dep = match.group(1)
            names = [n.strip() for n in match.group(2).split(',') if n.strip()]
            imports[mod].setdefault(dep, set()).update(names)
    errors = []
    for mod, deps in sorted(imports.items()):
        for dep, names in sorted(deps.items()):
            if dep not in exports:
                errors.append(f'{mod}: unknown module `{dep}`')
                continue
            if mod != 'main' and dep == 'main':
                errors.append(f'{mod}: imports main')
            missing = sorted(names - exports[dep])
            if missing:
                errors.append(f'{mod}: {dep} has no export {missing}')
    # Acyclicity.
    seen, order = set(), []
    def visit(mod, active):
        if mod in active:
            errors.append(f'import cycle through {mod}')
            return
        if mod in seen:
            return
        active.add(mod)
        for dep in imports.get(mod, {}):
            visit(dep, active)
        active.remove(mod)
        seen.add(mod)
        order.append(mod)
    for mod in sorted(exports):
        visit(mod, set())
    # Reachable modules from the entry.
    reachable, queue = set(), deque(['main'])
    while queue:
        mod = queue.popleft()
        if mod in reachable:
            continue
        reachable.add(mod)
        for dep in imports.get(mod, {}):
            if dep not in reachable:
                queue.append(dep)
    unreachable = sorted(set(exports) - reachable)
    if unreachable:
        errors.append(f'modules not reachable from main: {unreachable}')
    if errors:
        sys.exit('\n'.join(errors))
    print(f'compiler_deps: {len(exports)} modules, acyclic imports, all reachable from main')


if __name__ == '__main__':
    main()
