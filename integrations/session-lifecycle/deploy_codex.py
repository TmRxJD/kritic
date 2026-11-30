"""Add reviewed Codex hooks without changing host trust or automatic rollover policy."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil

from codex_host import EVENTS, selected, read_json
from lifecycle import policy

FILES = ('codex_host.py', 'lifecycle.py')


def install(runtime_root, hooks_path, enrollment_path, python):
    source = Path(__file__).resolve().parent
    python = Path(python).resolve(strict=True)
    enrollment_path = Path(enrollment_path).resolve(strict=True)
    enrollment = read_json(enrollment_path)
    for project in enrollment['projects']:
        selected(enrollment, project['root'])
        policy(read_json(project['policy']))
    fingerprint = hashlib.sha256(b''.join((source / name).read_bytes() for name in FILES)).hexdigest()
    runtime_root = Path(runtime_root).resolve()
    runtime = runtime_root / fingerprint[:20]
    runtime.mkdir(parents=True, exist_ok=True)
    for name in FILES:
        destination = runtime / name
        expected = (source / name).read_bytes()
        if destination.exists() and destination.read_bytes() != expected:
            raise ValueError('Versioned runtime content mismatch')
        if not destination.exists():
            shutil.copyfile(source / name, destination)
    hooks_path = Path(hooks_path)
    before = hooks_path.read_bytes() if hooks_path.exists() else None
    document = json.loads(before) if before else {}
    groups = document.setdefault('hooks', {})
    command = f'"{python.as_posix()}" -I "{(runtime / "codex_host.py").as_posix()}" --enrollment "{enrollment_path.as_posix()}"'
    manifest = runtime_root / 'active.json'
    previous = read_json(manifest) if manifest.exists() else None
    if previous and previous['hooks'] != str(hooks_path.resolve()):
        raise ValueError('Runtime root belongs to another hooks configuration')
    if previous and previous['command'] != command:
        for event, registrations in groups.items():
            kept = []
            for group in registrations:
                handlers = [h for h in group.get('hooks', []) if h.get('command') != previous['command']]
                if handlers:
                    kept.append(dict(group, hooks=handlers))
            groups[event] = kept
    for event in EVENTS:
        registrations = groups.setdefault(event, [])
        # Only identical registration is deduplicated. Never erase another integration.
        if not any(h.get('command') == command for g in registrations for h in g.get('hooks', [])):
            registrations.append({'hooks': [{'type': 'command', 'command': command, 'timeout': 10}]})
    after = (json.dumps(document, indent=2) + '\n').encode()
    backup = runtime / ('hooks-before-' + hashlib.sha256(before or b'').hexdigest()[:16] + '.json')
    if before is not None and not backup.exists():
        backup.write_bytes(before)
    if before != after:
        if (hooks_path.read_bytes() if hooks_path.exists() else None) != before:
            raise ValueError('Hooks changed concurrently; no replacement performed')
        hooks_path.parent.mkdir(parents=True, exist_ok=True)
        staged = hooks_path.with_name(hooks_path.name + '.kritic-lifecycle-new')
        with staged.open('xb') as stream:
            stream.write(after)
            stream.flush()
            os.fsync(stream.fileno())
        if (hooks_path.read_bytes() if hooks_path.exists() else None) != before:
            raise ValueError('Hooks changed before replacement; preserve staged file and reconcile')
        os.replace(staged, hooks_path)
    record = {'hooks': str(hooks_path.resolve()), 'command': command, 'runtime': str(runtime),
              'fingerprint': fingerprint, 'enrollment': str(enrollment_path)}
    staged_manifest = runtime_root / 'active.new.json'
    with staged_manifest.open('xb') as stream:
        stream.write((json.dumps(record, indent=2) + '\n').encode())
        stream.flush()
        os.fsync(stream.fileno())
    os.replace(staged_manifest, manifest)
    return {'runtime': str(runtime), 'hooks': str(hooks_path), 'enrollment': str(enrollment_path),
            'backup': str(backup) if before is not None else None, 'events': list(EVENTS),
            'trust': 'not_modified; review exact definitions in Codex /hooks', 'changed': before != after}


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--runtime-root', type=Path, required=True)
    parser.add_argument('--hooks', type=Path, required=True)
    parser.add_argument('--enrollment', type=Path, required=True)
    parser.add_argument('--python', type=Path, required=True)
    args = parser.parse_args()
    print(json.dumps(install(args.runtime_root, args.hooks, args.enrollment, args.python)))
