"""Isolated Python source adapter. Loaded-code evidence is cooperative, not tamper-proof."""
import hashlib
import importlib.abc
import importlib.machinery
import json
import marshal
import os
from pathlib import Path
import sys
import time
import traceback


def sha(data):
    return hashlib.sha256(data).hexdigest()


def main():
    manifest_path, result_path, run_id = sys.argv[1:]
    manifest = json.loads(Path(manifest_path).read_text(encoding='utf-8-sig'))
    pins = {os.path.normcase(str(Path(d['path']).resolve())): d for d in manifest['dependencies']}
    roots = [Path(p).resolve() for p in manifest['module_roots']]
    loaded = []
    failures = []
    entrypoint = str(Path(manifest['entrypoint']).resolve())
    # Adapter dependencies are already imported. Declared roots alone extend the
    # isolated interpreter path; never reuse a long-lived parent's module cache.
    sys.path[:0] = [str(p) for p in roots]
    sys.dont_write_bytecode = True

    def code_for(name, path, loader):
        resolved = str(Path(path).resolve())
        dependency = pins.get(os.path.normcase(resolved))
        if dependency is None or Path(resolved).suffix != '.py' or dependency['role'] == 'config':
            raise ImportError('Loaded source has no explicit Python source/SDK pin: ' + resolved)
        data = Path(resolved).read_bytes()
        if sha(data) != dependency['sha256']:
            raise ImportError('Loaded source pin mismatch: ' + resolved)
        # Compile exactly these verified bytes. -B alone only stops writes and
        # would still allow reading timestamp-valid stale pyc files.
        code = compile(data, resolved, 'exec', dont_inherit=True)
        if len(loaded) >= 256:
            raise ImportError('Adapter evidence exceeds 256 loaded source records')
        # Serialize locally compiled code solely to hash the observed code object.
        # nosemgrep: python.lang.security.audit.marshal.marshal-usage
        code_sha256 = sha(marshal.dumps(code))
        loaded.append({'module': name, 'path': resolved, 'resolved_loader': loader,
                       'executing_loader': 'wsnh-pinned-source-compile-v1',
                       'source_sha256': sha(data), 'code_sha256': code_sha256,
                       'code_filename': code.co_filename, 'observed_ns': time.time_ns()})
        return code

    class Loader(importlib.abc.Loader):
        def __init__(self, name, original):
            self.name, self.original = name, original

        def create_module(self, spec):
            return None

        def exec_module(self, module):
            origin = module.__spec__.origin
            module.__file__ = origin
            module.__cached__ = None
            code = code_for(self.name, origin, type(self.original).__module__ + '.' + type(self.original).__qualname__)
            # code_for verifies the explicit source pin before compiling in this child.
            # nosemgrep: python.lang.security.audit.exec-detected.exec-detected
            exec(code, module.__dict__)  # nosec B102

    class Finder(importlib.abc.MetaPathFinder):
        def find_spec(self, fullname, path=None, target=None):
            spec = importlib.machinery.PathFinder.find_spec(fullname, path, target)
            if spec is None or spec.origin in (None, 'built-in', 'frozen'):
                return spec
            origin = Path(spec.origin).resolve()
            protected = (os.path.normcase(str(origin)) in pins or
                         any(origin == root or root in origin.parents for root in roots))
            if protected:
                if (not isinstance(spec.loader, importlib.machinery.SourceFileLoader)
                        or origin.suffix != '.py'):
                    raise ImportError('Required local native/bytecode/custom loader attestation unsupported: ' + str(origin))
                spec.loader = Loader(fullname, spec.loader)
            return spec

    sys.meta_path.insert(0, Finder())
    # Reserved module collisions cannot silently turn a required SDK import into
    # an adapter/stdlib module that was loaded before installing the finder.
    preloaded = set(sys.modules)
    exit_code = 0
    try:
        for name in manifest['adapter']['required_modules']:
            if name in preloaded:
                raise ImportError('Required SDK module collides with adapter/preloaded module: ' + name)
        sys.argv = [entrypoint, *manifest['args']]
        namespace = {'__name__': '__main__', '__file__': entrypoint, '__package__': None,
                     '__spec__': None, '__builtins__': __builtins__}
        # The host authorizes execution; this loader verifies the entrypoint source pin.
        # nosemgrep: python.lang.security.audit.exec-detected.exec-detected
        exec(code_for('__main__', entrypoint, 'wsnh-entrypoint-source-v1'), namespace)  # nosec B102
    except SystemExit as error:
        exit_code = error.code if isinstance(error.code, int) else (0 if error.code is None else 1)
    except BaseException as error:
        failures.append(type(error).__name__ + ': ' + str(error))
        traceback.print_exc()
        exit_code = 1
    finally:
        records = {item['module']: item for item in loaded}
        for name in manifest['adapter']['required_modules']:
            module = sys.modules.get(name)
            record = records.get(name)
            if module is None or record is None:
                failures.append('Required module was not observed executing pinned source: ' + name)
            elif os.path.normcase(str(Path(getattr(module, '__file__', '')).resolve())) != os.path.normcase(record['path']):
                failures.append('Resolved loaded module path changed: ' + name)
        if manifest['adapter']['require_loaded_identity']:
            observed = {os.path.normcase(item['path']) for item in loaded}
            for path, dependency in pins.items():
                if dependency['role'] == 'sdk' and path not in observed:
                    failures.append('Required SDK pin was not observed executing source: ' + path)
        result = {'version': 1, 'run_id': run_id, 'pid': os.getpid(),
                  'executable': sys.executable, 'status': 'verified' if not failures else 'unverified',
                  'modules': loaded, 'failures': failures,
                  'coverage': 'Adapter observed pinned source compilation/code objects and module resolution; no hostile-code or native-extension attestation'}
        with open(result_path, 'x', encoding='utf8') as stream:
            json.dump(result, stream, sort_keys=True)
    return exit_code


if __name__ == '__main__':
    sys.exit(main())
