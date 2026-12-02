"""Fresh child execution behind the standalone WSNH JSON boundary.

This is a cooperative execution provider, not a sandbox or authorization system.
Only callers already authorized to execute the explicit manifest may invoke it.
"""
import hashlib
import json
import os
from pathlib import Path
import re
import stat
import subprocess  # nosec B404
import threading
import time
import uuid

MAX_MANIFEST = 65536
MAX_LOG = 65536


def digest(path):
    h = hashlib.sha256()
    with open(path, 'rb') as stream:
        for block in iter(lambda: stream.read(1024 * 1024), b''):
            h.update(block)
    return h.hexdigest()


def canonical(value):
    return hashlib.sha256(json.dumps(value, sort_keys=True, separators=(',', ':')).encode()).hexdigest()


def obj(value, fields):
    if not isinstance(value, dict) or set(value) != set(fields):
        raise ValueError('Expected exactly: ' + ', '.join(fields))


def absolute(value, directory=False):
    if (not isinstance(value, str) or not value or len(value) > 4096
            or any(ord(c) < 32 for c in value)):
        raise ValueError('Expected bounded absolute local path')
    path = Path(value)
    if not path.is_absolute() or value.startswith(('\\\\', '//')) or ':' in value[2:]:
        raise ValueError('Expected absolute local path without device or stream syntax')
    result = path.resolve(strict=True) if directory else path.resolve()
    if directory and not result.is_dir():
        raise ValueError('Expected existing directory')
    return str(result)


def pin(value):
    obj(value, ('path', 'sha256'))
    path = absolute(value['path'])
    if not re.fullmatch('[0-9a-f]{64}', value['sha256']):
        raise ValueError('Expected SHA-256 pin')
    if digest(path) != value['sha256']:
        raise ValueError('Dependency pin mismatch: ' + path)
    return path


def validate(manifest):
    if len(json.dumps(manifest).encode()) > MAX_MANIFEST:
        raise ValueError('Fresh manifest exceeds 64 KiB')
    obj(manifest, ('version', 'interpreter', 'cwd', 'entrypoint', 'args', 'dependencies',
                   'module_roots', 'adapter', 'environment', 'output_dir', 'timeout_s'))
    if type(manifest['version']) is not int or manifest['version'] != 1:
        raise ValueError('Fresh manifest version=1 required')
    interpreter = manifest['interpreter']
    obj(interpreter, ('kind', 'path', 'sha256'))
    if interpreter['kind'] not in ('python', 'node', 'bun'):
        raise ValueError('Unsupported interpreter')
    executable = pin({k: interpreter[k] for k in ('path', 'sha256')})
    expected = {'python': ('python', 'python3', 'python3.11', 'python.exe', 'python3.exe'),
                'node': ('node', 'node.exe'), 'bun': ('bun', 'bun.exe')}
    if Path(executable).name.lower() not in expected[interpreter['kind']]:
        raise ValueError('Interpreter kind/name mismatch; shells and arbitrary programs are unsupported')
    absolute(manifest['cwd'], directory=True)
    entrypoint = absolute(manifest['entrypoint'])
    if (not isinstance(manifest['args'], list) or len(manifest['args']) > 128
            or any(not isinstance(v, str) or len(v) > 8192 or '\0' in v for v in manifest['args'])):
        raise ValueError('Expected bounded explicit argument array')
    dependencies = manifest['dependencies']
    if not isinstance(dependencies, list) or not 1 <= len(dependencies) <= 256:
        raise ValueError('Expected 1..256 explicit dependencies')
    paths = set()
    for dependency in dependencies:
        obj(dependency, ('path', 'sha256', 'role'))
        if dependency['role'] not in ('source', 'sdk', 'config'):
            raise ValueError('Dependency role must be source/sdk/config')
        path = pin({k: dependency[k] for k in ('path', 'sha256')})
        if os.path.normcase(path) in paths:
            raise ValueError('Duplicate dependency')
        paths.add(os.path.normcase(path))
    if os.path.normcase(entrypoint) not in paths:
        raise ValueError('Entrypoint must be explicitly pinned')
    if not any(absolute(d['path']) == entrypoint and d['role'] == 'source' for d in dependencies):
        raise ValueError('Entrypoint requires a source pin')
    roots = manifest['module_roots']
    if not isinstance(roots, list) or len(roots) > 32 or len(set(roots)) != len(roots):
        raise ValueError('Expected explicit bounded module roots')
    for root in roots:
        absolute(root, directory=True)
    adapter = manifest['adapter']
    obj(adapter, ('kind', 'required_modules', 'require_loaded_identity'))
    if type(adapter['require_loaded_identity']) is not bool:
        raise ValueError('require_loaded_identity must be boolean')
    modules = adapter['required_modules']
    if (not isinstance(modules, list) or len(modules) > 64 or len(set(modules)) != len(modules)
            or any(not isinstance(m, str) or not re.fullmatch(r'[A-Za-z_]\w*(\.[A-Za-z_]\w*)*', m) for m in modules)):
        raise ValueError('Expected explicit bounded Python module names')
    if interpreter['kind'] == 'python':
        if adapter['kind'] != 'python-source-v1' or Path(entrypoint).suffix != '.py':
            raise ValueError('Python requires python-source-v1 and a .py entrypoint')
    elif adapter['kind'] != 'entrypoint-v1' or modules or adapter['require_loaded_identity']:
        raise ValueError('JS SDK loaded identity unsupported; required attestation denied')
    env = manifest['environment']
    if (not isinstance(env, dict) or len(env) > 128
            or any(not isinstance(k, str) or not k or '=' in k or '\0' in k
                   or not isinstance(v, str) or '\0' in v or len(v) > 8192 for k, v in env.items())):
        raise ValueError('Expected explicit bounded environment object')
    if any(k.upper().startswith(('PYTHON', 'NODE_', 'BUN_', 'WSNH_')) for k in env):
        raise ValueError('Runtime injection/cache environment variables are unsupported')
    out = absolute(manifest['output_dir'], directory=True)
    if any(Path(out) == Path(p) or Path(out) in Path(p).parents for p in [entrypoint, executable, *paths]):
        raise ValueError('Output directory cannot contain pinned inputs')
    timeout = manifest['timeout_s']
    if type(timeout) not in (float, int) or not 0.05 <= timeout <= 300:
        raise ValueError('timeout_s must be between 0.05 and 300')
    return manifest


def snapshot(manifest):
    result = {absolute(manifest['interpreter']['path']): digest(manifest['interpreter']['path'])}
    result.update({absolute(d['path']): digest(d['path']) for d in manifest['dependencies']})
    return result


def artifacts(root):
    def linked(path):
        attributes = getattr(path.lstat(), 'st_file_attributes', 0)
        return path.is_symlink() or bool(attributes & getattr(stat, 'FILE_ATTRIBUTE_REPARSE_POINT', 0))
    if linked(root):
        raise ValueError('Symlink/reparse output root unsupported')
    result = {}
    for path in root.rglob('*'):
        if linked(path):
            raise ValueError('Symlink/reparse output unsupported')
        if path.is_file() and path != root / 'receipt.json':
            if len(result) >= 256:
                raise ValueError('Output exceeds 256 files')
            result[path.relative_to(root).as_posix()] = digest(path)
    return result


def write_json(path, value):
    # Exclusive writes preserve unknown outcomes and prevent accidental replay.
    with open(path, 'x', encoding='utf8') as stream:
        json.dump(value, stream, sort_keys=True, indent=2)


def _drain(stream, path, counts):
    count = 0
    try:
        with open(path, 'xb') as output:
            for block in iter(lambda: stream.read(8192), b''):
                if count < MAX_LOG:
                    output.write(block[:MAX_LOG - count])
                count += len(block)
    finally:
        stream.close()
        counts[path.name] = {'bytes_observed': count, 'truncated': count > MAX_LOG}


def assert_current_provider():
    source = globals().get('__wsnh_source_sha256__')
    code = globals().get('__wsnh_code_sha256__')
    if not source or not code or digest(__file__) != source:
        raise ValueError('Stale or unattested provider module; invoke a fresh companion CLI process')
    return {'source_sha256': source, 'code_sha256': code}


def execute(manifest):
    loaded_provider = assert_current_provider()
    validate(manifest)
    run_id = uuid.uuid4().hex
    run_dir = Path(manifest['output_dir']) / run_id
    run_dir.mkdir()
    write_json(run_dir / 'manifest.json', manifest)
    before = snapshot(manifest)
    expected = {absolute(manifest['interpreter']['path']): manifest['interpreter']['sha256']}
    expected.update({absolute(d['path']): d['sha256'] for d in manifest['dependencies']})
    if before != expected:
        raise ValueError('Dependency changed before launch; prepare again')
    provider = Path(__file__).resolve()
    adapter = provider.with_name('python_adapter.py')
    implementation = {str(provider): digest(provider), str(adapter): digest(adapter)}
    if implementation[str(provider)] != loaded_provider['source_sha256']:
        raise ValueError('Provider changed before launch; invoke a fresh companion CLI process')
    kind = manifest['interpreter']['kind']
    command = ([manifest['interpreter']['path'], '-I', '-B', str(adapter),
                str(run_dir / 'manifest.json'), str(run_dir / 'loaded.json'), run_id]
               if kind == 'python' else
               [manifest['interpreter']['path'], manifest['entrypoint'], *manifest['args']])
    environment = dict(manifest['environment'], WSNH_RUN_DIR=str(run_dir), WSNH_RUN_ID=run_id)
    receipt = {'version': 1, 'run_id': run_id, 'manifest_sha256': canonical(manifest),
               'implementation': implementation, 'provider_loaded_code': loaded_provider, 'dependencies_before': before,
               'command': command, 'executable': absolute(manifest['interpreter']['path']),
               'cwd': absolute(manifest['cwd']), 'environment_sha256': canonical(environment),
               'started_ns': time.time_ns(), 'pid': None, 'status': 'launching',
               'process_freshness': 'new-child-per-invocation',
               'loaded_identity': {'status': 'unverified', 'reason': 'No adapter evidence yet'}}
    # Durable intent precedes launch: interruption never implies it is safe to replay.
    write_json(run_dir / 'intent.json', receipt)
    child = None
    readers = []
    counts = {}
    try:
        child = subprocess.Popen(command, cwd=manifest['cwd'], env=environment,  # nosec B603
                                 stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                                 creationflags=getattr(subprocess, 'CREATE_NO_WINDOW', 0))
        receipt['pid'] = child.pid
        write_json(run_dir / 'started.json', {'run_id': run_id, 'pid': child.pid,
                                            'observed_ns': time.time_ns()})
        for name, stream in [('stdout.log', child.stdout), ('stderr.log', child.stderr)]:
            reader = threading.Thread(target=_drain, args=(stream, run_dir / name, counts), daemon=True)
            reader.start()
            readers.append(reader)
        try:
            child.wait(timeout=manifest['timeout_s'])
            receipt['status'] = 'succeeded' if child.returncode == 0 else 'failed'
        except subprocess.TimeoutExpired:
            child.kill()
            child.wait()
            receipt['status'] = 'timed_out'
        receipt['returncode'] = child.returncode
    except OSError as error:
        receipt.update(status='launch_failed', error=str(error), returncode=None)
    finally:
        for reader in readers:
            reader.join(timeout=2)
        receipt['logs'] = counts
        receipt['log_capture_complete'] = not any(reader.is_alive() for reader in readers)
        if not receipt['log_capture_complete']:
            receipt['status'] = 'capture_incomplete'
        receipt['finished_ns'] = time.time_ns()
        try:
            after = snapshot(manifest)
            receipt['dependencies_after'] = after
            if before != after or any(digest(p) != h for p, h in implementation.items()):
                receipt['status'] = 'invalidated'
                receipt['error'] = 'Dependency or adapter changed during run; outputs rejected'
        except OSError as error:
            receipt.update(status='invalidated', error=str(error))
        loaded_path = run_dir / 'loaded.json'
        if kind == 'python' and loaded_path.is_file():
            try:
                if loaded_path.stat().st_size > 262144:
                    raise ValueError('Adapter evidence exceeds bound')
                loaded = json.loads(loaded_path.read_text(encoding='utf8'))
                if loaded['run_id'] != run_id or loaded['pid'] != receipt['pid']:
                    raise ValueError('Adapter process/result identity mismatch')
                if absolute(loaded['executable']) != absolute(manifest['interpreter']['path']):
                    raise ValueError('Adapter resolved interpreter identity mismatch')
                receipt['loaded_identity'] = loaded
                if receipt['status'] == 'succeeded' and loaded['status'] != 'verified':
                    receipt.update(status='attestation_failed', error='Required Python source/module attestation missing')
            except (ValueError, KeyError, OSError) as error:
                receipt.update(status='attestation_failed', error=str(error))
        elif kind == 'python' and receipt['status'] == 'succeeded':
            receipt.update(status='attestation_failed', error='Python adapter receipt missing')
        elif kind != 'python':
            receipt['loaded_identity'] = {'status': 'unverified', 'reason':
                'Fresh JS entrypoint process only; actual loaded SDK/transpiler code is not attested'}
        try:
            receipt['artifacts'] = artifacts(run_dir)
        except (OSError, ValueError) as error:
            receipt.update(status='invalidated', error=str(error), artifacts={})
        write_json(run_dir / 'receipt.json', receipt)
    return {'receipt': str(run_dir / 'receipt.json'), 'run_id': run_id, 'status': receipt['status']}


def validate_receipt(manifest, receipt_path):
    loaded_provider = assert_current_provider()
    validate(manifest)
    path = Path(absolute(receipt_path))
    if path.stat().st_size > 262144:
        raise ValueError('Receipt exceeds 256 KiB')
    receipt = json.loads(path.read_text(encoding='utf8'))
    if receipt.get('status') != 'succeeded':
        raise ValueError('Receipt has no successful reusable outcome; never replay unknown execution')
    if receipt.get('manifest_sha256') != canonical(manifest):
        raise ValueError('Stale receipt: manifest changed')
    if receipt.get('dependencies_after') != snapshot(manifest):
        raise ValueError('Stale receipt: dependencies changed')
    current = {str(Path(__file__).resolve()): digest(__file__),
               str(Path(__file__).with_name('python_adapter.py').resolve()):
                   digest(Path(__file__).with_name('python_adapter.py'))}
    if receipt.get('implementation') != current or receipt.get('provider_loaded_code') != loaded_provider:
        raise ValueError('Stale receipt: provider/adapter changed')
    if path.parent.parent.resolve() != Path(manifest['output_dir']).resolve() or path.parent.name != receipt.get('run_id'):
        raise ValueError('Receipt output/run identity mismatch')
    if receipt.get('artifacts') != artifacts(path.parent):
        raise ValueError('Receipt artifact changed or output set changed')
    for name, sha in receipt.get('artifacts', {}).items():
        target = path.parent / name
        if target.resolve().is_relative_to(path.parent.resolve()) is False or target.is_symlink() or digest(target) != sha:
            raise ValueError('Receipt artifact changed: ' + name)
    return {'valid': True, 'run_id': receipt['run_id'], 'receipt': str(path),
            'coverage': 'Local cooperative receipt; not a cryptographic execution attestation or authorization'}


def run(request):
    if request.get('action') == 'fresh_schema':
        obj(request, ('action', 'preparation'))
        if type(request['preparation']) is not bool:
            raise ValueError('preparation must be boolean')
        return schema(request['preparation'])
    if request.get('action') == 'fresh_prepare':
        obj(request, ('action', 'specification', 'previous_manifest'))
        return prepare(request['specification'], request['previous_manifest'])
    if request.get('action') == 'fresh_execute':
        obj(request, ('action', 'manifest'))
        return execute(request['manifest'])
    obj(request, ('action', 'manifest', 'receipt'))
    if request['action'] != 'fresh_validate_receipt':
        raise ValueError('Unknown fresh execution action')
    return validate_receipt(request['manifest'], request['receipt'])



def prepare(specification, previous_manifest=None):
    """Snapshot only caller-declared inputs; never discover or choose an SDK."""
    # The explicit dependency paths/roles and every execution setting remain
    # mandatory. Only SHA pins are filled by this preparation step.
    manifest = json.loads(json.dumps(specification))
    obj(manifest['interpreter'], ('kind', 'path'))
    manifest['interpreter']['path'] = absolute(manifest['interpreter']['path'])
    manifest['interpreter']['sha256'] = digest(manifest['interpreter']['path'])
    for dependency in manifest['dependencies']:
        obj(dependency, ('path', 'role'))
        dependency['path'] = absolute(dependency['path'])
        dependency['sha256'] = digest(dependency['path'])
    manifest['entrypoint'] = absolute(manifest['entrypoint'])
    manifest['cwd'] = absolute(manifest['cwd'], directory=True)
    manifest['output_dir'] = absolute(manifest['output_dir'], directory=True)
    manifest['module_roots'] = [absolute(p, directory=True) for p in manifest['module_roots']]
    validate(manifest)
    old = {} if previous_manifest is None else {
        d['path']: d['sha256'] for d in previous_manifest['dependencies']}
    changes = [{'path': d['path'], 'before': old.get(d['path']), 'after': d['sha256']}
               for d in manifest['dependencies'] if old.get(d['path']) != d['sha256']]
    return {'manifest': manifest, 'dependency_changes': changes,
            'execution_configuration_changed': previous_manifest is not None and
                canonical(previous_manifest) != canonical(manifest),
            'coverage': 'Current explicit paths snapshotted; no execution, SDK selection or old receipt approval'}



def schema(preparation=False):
    """Return the strict manifest schema; no workspace discovery or model required."""
    path = {'type': 'string', 'minLength': 1, 'maxLength': 4096}
    sha = {'type': 'string', 'pattern': '^[0-9a-f]{64}$'}
    def record(fields):
        return {'type': 'object', 'properties': fields, 'required': list(fields),
                'additionalProperties': False}
    interpreter = {'kind': {'enum': ['python', 'node', 'bun']}, 'path': path}
    dependency = {'path': path, 'role': {'enum': ['source', 'sdk', 'config']}}
    if not preparation:
        interpreter['sha256'] = sha
        dependency['sha256'] = sha
    return record({
        'version': {'const': 1}, 'interpreter': record(interpreter), 'cwd': path,
        'entrypoint': path,
        'args': {'type': 'array', 'maxItems': 128, 'items': {'type': 'string', 'maxLength': 8192}},
        'dependencies': {'type': 'array', 'minItems': 1, 'maxItems': 256, 'items': record(dependency)},
        'module_roots': {'type': 'array', 'maxItems': 32, 'uniqueItems': True, 'items': path},
        'adapter': record({'kind': {'enum': ['python-source-v1', 'entrypoint-v1']},
                           'required_modules': {'type': 'array', 'maxItems': 64, 'uniqueItems': True,
                                                'items': {'type': 'string', 'pattern': r'^[A-Za-z_]\w*(\.[A-Za-z_]\w*)*$'}},
                           'require_loaded_identity': {'type': 'boolean'}}),
        'environment': {'type': 'object', 'maxProperties': 128,
                        'additionalProperties': {'type': 'string', 'maxLength': 8192}},
        'output_dir': path, 'timeout_s': {'type': 'number', 'minimum': .05, 'maximum': 300}})
