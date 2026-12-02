"""Install only the standalone WSNH bundle into an immutable content-addressed directory.

No host configuration, hook, plugin registry or coordinator runtime is modified.
"""
import argparse
import hashlib
import json
from pathlib import Path
import sys

FILES = ('companion.py', 'validator.py', 'plan.schema.json', 'plugin.toml',
         'fresh_execution.py', 'python_adapter.py', 'fresh.schema.json', 'fresh-spec.schema.json')


def install(root, interpreter):
    if not Path(root).is_absolute() or not Path(interpreter).is_absolute():
        raise ValueError('Absolute installation root and interpreter required')
    source = Path(__file__).resolve().parent
    root, interpreter = Path(root).resolve(), Path(interpreter).resolve()
    if not root.is_absolute() or not interpreter.is_file():
        raise ValueError('Existing absolute interpreter and permanent installation root required')
    payload = {name: (source / name).read_bytes() for name in FILES}
    # Version identity includes the actual chosen interpreter and unmodified bundle.
    identity = hashlib.sha256(json.dumps({
        'interpreter': str(interpreter),
        'interpreter_sha256': hashlib.sha256(interpreter.read_bytes()).hexdigest(),
        'files': {name: hashlib.sha256(data).hexdigest() for name, data in payload.items()}
    }, sort_keys=True).encode()).hexdigest()
    destination = root / identity
    destination.mkdir(parents=True, exist_ok=True)
    # Bind the installed manifest directly to this interpreter and entrypoint.
    text = payload['plugin.toml'].decode('utf8')
    command = 'command = ' + json.dumps([str(interpreter), '-I', '-B', str(destination / 'companion.py')])
    text = '\n'.join(command if line.startswith('command = ') else line for line in text.splitlines()) + '\n'
    payload['plugin.toml'] = text.encode('utf8')
    for name, data in payload.items():
        path = destination / name
        if path.exists():
            if path.read_bytes() != data:
                raise ValueError('Refusing to overwrite different installed bytes: ' + str(path))
        else:
            with open(path, 'xb') as stream:
                stream.write(data)
    receipt = {'version': 1, 'root': str(destination), 'content_id': identity,
        'interpreter': str(interpreter), 'entrypoint': str(destination / 'companion.py'),
        'command': [str(interpreter), '-I', '-B', str(destination / 'companion.py')],
        'files': {name: hashlib.sha256((destination / name).read_bytes()).hexdigest() for name in FILES},
        'coverage': 'Standalone immutable bundle only; no host registration, hooks, core bindings or services changed'}
    receipt_path = destination / 'installation.json'
    raw = (json.dumps(receipt, sort_keys=True, indent=2) + '\n').encode()
    if receipt_path.exists() and receipt_path.read_bytes() != raw:
        raise ValueError('Installation receipt mismatch')
    if not receipt_path.exists():
        with open(receipt_path, 'xb') as stream:
            stream.write(raw)
    return receipt


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--root', required=True)
    parser.add_argument('--python', required=True)
    args = parser.parse_args()
    print(json.dumps(install(args.root, args.python)))
