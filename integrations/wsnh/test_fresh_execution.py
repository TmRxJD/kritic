"""Low-impact real child-process regressions; all fixtures remain in permanent evidence."""
import copy
import json
import os
from pathlib import Path
import py_compile
import subprocess  # nosec B404
import sys
import time
import unittest
import uuid

sys.path.insert(0, str(Path(__file__).resolve().parent))
import types
import marshal
import hashlib
_provider_path = Path(__file__).with_name('fresh_execution.py')
_provider_bytes = _provider_path.read_bytes()
_provider_code = compile(_provider_bytes, str(_provider_path), 'exec')
fresh = types.ModuleType('test_wsnh_fresh_execution')
fresh.__file__ = str(_provider_path)
fresh.__wsnh_source_sha256__ = hashlib.sha256(_provider_bytes).hexdigest()
# Serialize the locally compiled test provider for its digest.
# nosemgrep: python.lang.security.audit.marshal.marshal-usage
fresh.__wsnh_code_sha256__ = hashlib.sha256(marshal.dumps(_provider_code)).hexdigest()
# The test compiles its sibling provider source.
# nosemgrep: python.lang.security.audit.exec-detected.exec-detected
exec(_provider_code, fresh.__dict__)  # nosec B102


class FreshExecutionTests(unittest.TestCase):
    def setUp(self):
        self.root = Path(os.environ['WSNH_TEST_ROOT']) / uuid.uuid4().hex
        self.root.mkdir(parents=True)
        self.out = self.root / 'outputs'
        self.out.mkdir()
        self.sdk = self.root / 'fixture_sdk.py'
        self.sdk.write_text('VALUE = "old"\n', encoding='utf8')
        self.entry = self.root / 'producer.py'
        self.entry.write_text('import fixture_sdk, os\nfrom pathlib import Path\n'
            'Path(os.environ["WSNH_RUN_DIR"], "value.txt").write_text(fixture_sdk.VALUE)\n', encoding='utf8')
        self.spec = {'version': 1,
            'interpreter': {'kind': 'python', 'path': sys.executable},
            'cwd': str(self.root), 'entrypoint': str(self.entry), 'args': [],
            'dependencies': [{'path': str(self.entry), 'role': 'source'},
                             {'path': str(self.sdk), 'role': 'sdk'}],
            'module_roots': [str(self.root)],
            'adapter': {'kind': 'python-source-v1', 'required_modules': ['fixture_sdk'],
                        'require_loaded_identity': True},
            'environment': {k: os.environ[k] for k in ('SystemRoot', 'WINDIR') if k in os.environ},
            'output_dir': str(self.out), 'timeout_s': 5}
        self.manifest = fresh.prepare(self.spec)['manifest']

    def execute(self, manifest=None):
        result = fresh.execute(manifest or self.manifest)
        receipt = json.loads(Path(result['receipt']).read_text())
        return result, receipt, Path(result['receipt']).parent

    def test_sdk_source_same_name_and_valid_stale_pyc_are_fresh(self):
        old_stat = self.sdk.stat()
        py_compile.compile(str(self.sdk), doraise=True)
        first, a, ad = self.execute()
        self.assertEqual(a['status'], 'succeeded', a)
        self.assertEqual((ad / 'value.txt').read_text(), 'old')
        self.sdk.write_text('VALUE = "new"\n', encoding='utf8')
        os.utime(self.sdk, ns=(old_stat.st_atime_ns, old_stat.st_mtime_ns))
        prepared = fresh.prepare(self.spec, self.manifest)
        self.assertEqual(len(prepared['dependency_changes']), 1)
        second, b, bd = self.execute(prepared['manifest'])
        self.assertEqual(b['status'], 'succeeded', b)
        self.assertEqual((bd / 'value.txt').read_text(), 'new')
        self.assertNotEqual(a['pid'], b['pid'])
        self.assertNotEqual(a['run_id'], b['run_id'])
        modules = b['loaded_identity']['modules']
        sdk = next(m for m in modules if m['module'] == 'fixture_sdk')
        self.assertEqual(sdk['path'], str(self.sdk.resolve()))
        self.assertEqual(sdk['source_sha256'], fresh.digest(self.sdk))
        self.assertEqual(len(sdk['code_sha256']), 64)
        with self.assertRaisesRegex(ValueError, 'manifest changed'):
            fresh.validate_receipt(prepared['manifest'], first['receipt'])

    def test_entrypoint_replacement_and_stale_pin_denied(self):
        first, _, _ = self.execute()
        self.entry.write_text(self.entry.read_text().replace('fixture_sdk.VALUE', '"updated-entry"'))
        with self.assertRaisesRegex(ValueError, 'pin mismatch'):
            fresh.execute(self.manifest)
        new = fresh.prepare(self.spec, self.manifest)['manifest']
        _, receipt, directory = self.execute(new)
        self.assertEqual(receipt['status'], 'succeeded')
        self.assertEqual((directory / 'value.txt').read_text(), 'updated-entry')
        with self.assertRaisesRegex(ValueError, 'manifest changed'):
            fresh.validate_receipt(new, first['receipt'])

    def test_receipt_current_then_changed_config_or_output_rejected(self):
        result, receipt, directory = self.execute()
        self.assertTrue(fresh.validate_receipt(self.manifest, result['receipt'])['valid'])
        changed = copy.deepcopy(self.manifest)
        changed['args'] = ['different']
        with self.assertRaisesRegex(ValueError, 'manifest changed'):
            fresh.validate_receipt(changed, result['receipt'])
        (directory / 'value.txt').write_text('tampered')
        with self.assertRaisesRegex(ValueError, 'artifact changed'):
            fresh.validate_receipt(self.manifest, result['receipt'])

    def test_changed_during_run_rejected(self):
        self.entry.write_text('import fixture_sdk\nfrom pathlib import Path\n'
                             'Path(fixture_sdk.__file__).write_text("VALUE = 2\\n")\n')
        manifest = fresh.prepare(self.spec)['manifest']
        _, receipt, _ = self.execute(manifest)
        self.assertEqual(receipt['status'], 'invalidated')
        self.assertIn('changed during run', receipt['error'])

    def test_failure_and_timeout_are_terminal_no_replay(self):
        for source, timeout, expected in [('raise RuntimeError("fixture-failure")\n', 5, 'failed'),
                                         ('import time\ntime.sleep(4)\n', .1, 'timed_out')]:
            self.entry.write_text(source)
            self.spec['timeout_s'] = timeout
            manifest = fresh.prepare(self.spec)['manifest']
            result, receipt, directory = self.execute(manifest)
            self.assertEqual(receipt['status'], expected, receipt)
            self.assertIsNotNone(receipt['returncode'])
            self.assertTrue((directory / 'intent.json').is_file())
            self.assertTrue((directory / 'started.json').is_file())
            with self.assertRaisesRegex(ValueError, 'never replay'):
                fresh.validate_receipt(manifest, result['receipt'])

    def test_unknown_intent_does_not_replay(self):
        directory = self.out / ('f' * 32)
        directory.mkdir()
        (directory / 'intent.json').write_text('{}')
        with self.assertRaises(FileNotFoundError):
            fresh.validate_receipt(self.manifest, str(directory / 'receipt.json'))
        self.assertEqual(list(directory.iterdir()), [directory / 'intent.json'])

    def test_unpinned_local_import_and_missing_sdk_attestation_fail(self):
        self.entry.write_text('import not_pinned\n')
        (self.root / 'not_pinned.py').write_text('X = 1\n')
        _, receipt, directory = self.execute(fresh.prepare(self.spec)['manifest'])
        self.assertEqual(receipt['status'], 'failed')
        self.assertIn('no explicit Python', (directory / 'stderr.log').read_text())
        self.entry.write_text('print("SDK not used")\n')
        _, receipt, _ = self.execute(fresh.prepare(self.spec)['manifest'])
        self.assertEqual(receipt['status'], 'attestation_failed')

    def test_preloaded_module_collision_and_bytecode_sdk_explicit(self):
        self.spec['adapter']['required_modules'] = ['json']
        _, receipt, _ = self.execute(fresh.prepare(self.spec)['manifest'])
        self.assertEqual(receipt['status'], 'failed')
        self.assertIn('collides', ' '.join(receipt['loaded_identity']['failures']))
        self.spec['adapter']['required_modules'] = ['fixture_sdk']
        py_compile.compile(str(self.sdk), cfile=str(self.root / 'fixture_sdk.pyc'), doraise=True)
        # Preserve source evidence: rename inside the test-owned permanent fixture.
        self.sdk.rename(self.root / 'fixture_sdk.source-evidence')
        self.spec['dependencies'][1]['path'] = str(self.root / 'fixture_sdk.pyc')
        _, receipt, directory = self.execute(fresh.prepare(self.spec)['manifest'])
        self.assertEqual(receipt['status'], 'failed')
        self.assertIn('bytecode/custom loader attestation unsupported', (directory / 'stderr.log').read_text())

    def test_strict_manifest_rejects_missing_extra_shell_and_js_attestation(self):
        for key in ('args', 'environment', 'dependencies', 'adapter'):
            invalid = copy.deepcopy(self.manifest)
            del invalid[key]
            with self.assertRaises(ValueError):
                fresh.validate(invalid)
        invalid = copy.deepcopy(self.manifest)
        invalid['shell'] = True
        with self.assertRaises(ValueError):
            fresh.validate(invalid)
        invalid = copy.deepcopy(self.manifest)
        invalid['interpreter']['kind'] = 'node'
        with self.assertRaisesRegex(ValueError, 'kind/name mismatch'):
            fresh.validate(invalid)
        invalid = copy.deepcopy(self.manifest)
        invalid['environment']['PYTHONPATH'] = str(self.root)
        with self.assertRaisesRegex(ValueError, 'injection/cache'):
            fresh.validate(invalid)

    def test_companion_prepare_execute_validate(self):
        companion = Path(__file__).with_name('companion.py')
        def call(request):
            # The command is the test interpreter plus a fixed sibling; fixture JSON is data.
            # nosemgrep: python.django.security.injection.command.subprocess-injection.subprocess-injection
            result = subprocess.run([sys.executable, '-I', '-B', str(companion),  # nosec B603
                '--request-json', json.dumps(request)], capture_output=True, text=True, timeout=15,
                creationflags=getattr(subprocess, 'CREATE_NO_WINDOW', 0))
            self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
            return json.loads(result.stdout)
        prepared = call({'action': 'fresh_prepare', 'specification': self.spec, 'previous_manifest': None})
        run = call({'action': 'fresh_execute', 'manifest': prepared['manifest']})
        self.assertEqual(run['status'], 'succeeded')
        checked = call({'action': 'fresh_validate_receipt', 'manifest': prepared['manifest'], 'receipt': run['receipt']})
        self.assertTrue(checked['valid'])

    def test_logs_bounded_and_output_snapshot_preserved(self):
        self.entry.write_text(self.entry.read_text() + '\nprint("x" * 100000)\n')
        _, receipt, directory = self.execute(fresh.prepare(self.spec)['manifest'])
        self.assertEqual(receipt['status'], 'succeeded')
        self.assertTrue(receipt['logs']['stdout.log']['truncated'])
        self.assertEqual((directory / 'stdout.log').stat().st_size, fresh.MAX_LOG)



    def test_node_and_bun_fresh_entrypoint_and_required_attestation_denial(self):
        runtimes = json.loads(os.environ.get('WSNH_JS_RUNTIMES', '{}'))
        self.assertTrue(runtimes, 'Explicit existing runtimes required for this acceptance check')
        for kind, executable in runtimes.items():
            with self.subTest(kind=kind):
                sdk = self.root / ('sdk-' + kind + '.mjs')
                entry = self.root / ('producer-' + kind + ('.ts' if kind == 'bun' else '.mjs'))
                sdk.write_text('export const value = "old-js";\n')
                entry.write_text('import {writeFileSync} from "node:fs";\n'
                                 'import {value} from "./' + sdk.name + '";\n'
                                 'writeFileSync(process.env.WSNH_RUN_DIR + "/js-value.txt", value);\n')
                specification = copy.deepcopy(self.spec)
                specification.update(interpreter={'kind': kind, 'path': executable},
                    entrypoint=str(entry), dependencies=[{'path': str(entry), 'role': 'source'},
                        {'path': str(sdk), 'role': 'sdk'}], module_roots=[],
                    adapter={'kind': 'entrypoint-v1', 'required_modules': [], 'require_loaded_identity': False})
                first = fresh.prepare(specification)['manifest']
                _, receipt, directory = self.execute(first)
                self.assertEqual(receipt['status'], 'succeeded', receipt)
                self.assertEqual(receipt['loaded_identity']['status'], 'unverified')
                self.assertEqual((directory / 'js-value.txt').read_text(), 'old-js')
                sdk.write_text('export const value = "new-js";\n')
                second = fresh.prepare(specification, first)['manifest']
                _, receipt2, directory2 = self.execute(second)
                self.assertEqual(receipt2['status'], 'succeeded', receipt2)
                self.assertEqual((directory2 / 'js-value.txt').read_text(), 'new-js')
                self.assertNotEqual(receipt['run_id'], receipt2['run_id'])
                self.assertNotEqual(receipt['pid'], receipt2['pid'])
                second['adapter']['require_loaded_identity'] = True
                with self.assertRaisesRegex(ValueError, 'attestation denied'):
                    fresh.execute(second)

    def test_schema_and_preparation_strictness(self):
        self.assertEqual(set(fresh.schema()['properties']), set(self.manifest))
        self.assertEqual(set(fresh.schema(True)['properties']), set(self.spec))
        invalid = copy.deepcopy(self.spec)
        invalid['dependencies'][0]['sha256'] = '0' * 64
        with self.assertRaises(ValueError):
            fresh.prepare(invalid)



    def test_changed_provider_ignores_timestamp_valid_stale_pyc(self):
        import shutil
        bundle = self.root / 'helper-bundle'
        bundle.mkdir()
        for name in ('companion.py', 'validator.py', 'fresh_execution.py', 'python_adapter.py'):
            shutil.copy2(Path(__file__).with_name(name), bundle / name)
        helper = bundle / 'fresh_execution.py'
        before = helper.stat()
        py_compile.compile(str(helper), doraise=True)
        helper.write_text(helper.read_text(encoding='utf8').replace('MAX_LOG = 65536', 'MAX_LOG = 32768'), encoding='utf8')
        os.utime(helper, ns=(before.st_atime_ns, before.st_mtime_ns))
        self.entry.write_text(self.entry.read_text() + '\nprint("x" * 100000)\n')
        manifest = fresh.prepare(self.spec)['manifest']
        # Launch the companion copied by the fixture above.
        result = subprocess.run([sys.executable, '-I', '-B', str(bundle / 'companion.py'),  # nosec B603
            '--request-json', json.dumps({'action': 'fresh_execute', 'manifest': manifest})],
            capture_output=True, text=True, timeout=15,
            creationflags=getattr(subprocess, 'CREATE_NO_WINDOW', 0))
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        run = json.loads(result.stdout)
        self.assertEqual(run['status'], 'succeeded')
        self.assertEqual((Path(run['receipt']).parent / 'stdout.log').stat().st_size, 32768)


    def test_plugin_envelope_does_not_approve_failed_execution(self):
        self.entry.write_text('raise RuntimeError("fixture plugin failure")\n'.replace('\\n', '\n'))
        manifest = fresh.prepare(self.spec)['manifest']
        # Launch the companion beside the test, with fixture JSON as data.
        result = subprocess.run([sys.executable, '-I', '-B', str(Path(__file__).with_name('companion.py')),  # nosec B603
            '--request-json', json.dumps({'args': {'request': {'action': 'fresh_execute', 'manifest': manifest}}})],
            capture_output=True, text=True, timeout=15,
            creationflags=getattr(subprocess, 'CREATE_NO_WINDOW', 0))
        self.assertEqual(result.returncode, 0)
        envelope = json.loads(result.stdout)
        self.assertFalse(envelope['approval'])
        self.assertFalse(envelope['ok'])
        self.assertEqual(envelope['task']['status'], 'failed')

    def test_cached_or_unattested_provider_rejected_before_execution(self):
        helper = self.root / 'cached_provider.py'
        helper.write_bytes(_provider_bytes)
        code = compile(_provider_bytes, str(helper), 'exec')
        cached = types.ModuleType('cached_wsnh_provider')
        cached.__file__ = str(helper)
        cached.__wsnh_source_sha256__ = hashlib.sha256(_provider_bytes).hexdigest()
        # Serialize the compiled fixture code for its digest.
        # nosemgrep: python.lang.security.audit.marshal.marshal-usage
        cached.__wsnh_code_sha256__ = hashlib.sha256(marshal.dumps(code)).hexdigest()
        # Execute the code compiled from the provider bytes written by this fixture.
        # nosemgrep: python.lang.security.audit.exec-detected.exec-detected
        exec(code, cached.__dict__)  # nosec B102
        helper.write_bytes(_provider_bytes + b'\n# changed helper source\n')
        with self.assertRaisesRegex(ValueError, 'Stale or unattested provider module'):
            cached.execute(self.manifest)
        self.assertEqual(list(self.out.iterdir()), [])

if __name__ == '__main__':
    unittest.main()
