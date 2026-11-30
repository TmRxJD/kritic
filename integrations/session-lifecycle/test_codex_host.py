import json
from pathlib import Path
import sys
import os
# Only the fixed current interpreter and fixture script are executed, without a shell.
import subprocess  # nosec B404
import tempfile
import unittest

from codex_host import handle
from deploy_codex import install


class CodexHostTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name).resolve()
        self.policy_path = self.root / 'policy.json'
        self.cfg = {'version': 1, 'mode': 'enforce', 'authorization': 'explicit native hook fixture',
                    'conversation_limits': {'model_responses': 2}}
        self.policy_path.write_text(json.dumps(self.cfg))
        self.enrollment = {'version': 1, 'projects': [{'root': str(self.root), 'task_id': 'task',
            'policy': str(self.policy_path), 'database': str(self.root / 'state.sqlite3'),
            'evidence': str(self.root / 'evidence')}]}
        self.enrollment_path = self.root / 'enrollment.json'
        self.enrollment_path.write_text(json.dumps(self.enrollment))

    def hook(self, event, **values):
        payload = dict(hook_event_name=event, session_id='thread', cwd=str(self.root), turn_id='turn')
        payload.update(values)
        return handle(payload, self.enrollment, self.enrollment_path)

    def model(self, request, attempt=1, **extra):
        return self.hook('PostModelRequest', thread_id='thread', request_id=request,
            attempt_number=attempt, kind=extra.pop('kind', 'sampling'), status='completed',
            token_usage={'input_tokens': 243000, 'output_tokens': 100, 'reasoning_output_tokens': 90}, **extra)

    def test_each_attempt_counted_once_and_model_hook_never_blocks(self):
        self.assertEqual(self.model('r1')[0], {})
        self.model('r1')
        output, result = self.model('r1', 2)
        self.assertEqual(output, {})
        self.assertEqual(result['conversation']['model_responses'], 2)
        self.assertEqual(result['conversation']['output_tokens'], 200)
        self.assertTrue(result['rotation_due'])

    def test_attached_conversation_history_is_unknown_not_zero(self):
        _, result = self.model('r1')
        self.assertIn('host_event_coverage', result['unknown_metrics'])
        self.assertTrue(result['coverage_gaps'])

    def test_fresh_start_then_resume_preserves_capture_origin(self):
        self.hook('SessionStart', source='startup')
        _, result = self.model('r1')
        self.assertNotIn('host_event_coverage', result['unknown_metrics'])
        _, resumed = self.hook('SessionStart', source='resume')
        self.assertEqual(resumed['conversation']['model_responses'], 1)
        self.assertNotIn('host_event_coverage', resumed['unknown_metrics'])

    def test_stop_ends_continuations_and_next_prompt_is_gated(self):
        self.model('r1')
        self.model('r2')
        output, _ = self.hook('Stop', stop_hook_active=False)
        self.assertFalse(output['continue'])
        self.assertNotIn('decision', output)
        output, _ = self.hook('UserPromptSubmit', prompt='Continue')
        self.assertEqual(output['decision'], 'block')
        self.assertIn(json.dumps(str(self.enrollment_path)), output['reason'])
        self.assertNotIn('<actual-thread-id>', output['reason'])

    def test_identical_later_stop_cannot_reuse_earlier_allow_state(self):
        self.model('r1')
        self.assertNotIn('continue', self.hook('Stop', stop_hook_active=False)[0])
        self.model('r2')
        self.assertFalse(self.hook('Stop', stop_hook_active=False)[0]['continue'])

    def test_identical_later_compaction_does_not_return_old_metrics(self):
        self.model('r1')
        self.hook('PostCompact', trigger='auto')
        self.model('r2')
        _, result = self.hook('PostCompact', trigger='auto')
        self.assertEqual(result['conversation']['model_responses'], 2)
        self.assertIsNone(result['context_tokens'])

    def test_compaction_keeps_conversation_count_but_clears_unknown_current_context(self):
        self.model('r1')
        _, result = self.hook('PostCompact', trigger='auto')
        self.assertEqual(result['conversation']['model_responses'], 1)
        self.assertIsNone(result['context_tokens'])
        self.assertEqual(self.hook('SessionStart', source='compact')[1]['conversation']['model_responses'], 1)

    def test_maintenance_attempt_does_not_replace_task_context(self):
        self.model('r1')
        self.hook('PostCompact', trigger='auto')
        _, result = self.model('compaction', kind='background_compaction')
        self.assertEqual(result['conversation']['model_responses'], 2)
        self.assertIsNone(result['context_tokens'])

    def test_tool_requests_not_double_counted_or_retained_with_arguments(self):
        self.model('r1')
        self.hook('PreToolUse', tool_use_id='tool1', tool_name='exec_command', tool_input={'example_argument': 'DO_NOT_RETAIN'})
        _, result = self.hook('PreToolUse', tool_use_id='tool1', tool_name='exec_command', tool_input={'example_argument': 'DO_NOT_RETAIN'})
        self.assertEqual(result['conversation']['tool_calls'], 1)
        self.assertFalse(any('DO_NOT_RETAIN' in p.read_text() for p in (self.root / 'evidence').rglob('*.json')))

    def test_distinct_threads_are_not_folded_into_shared_session(self):
        self.model('r1')
        _, result = self.hook('PostModelRequest', thread_id='child-thread', request_id='r-child',
            attempt_number=1, kind='sampling', status='completed', token_usage=None)
        self.assertEqual(result['conversation']['model_responses'], 1)
        self.assertIsNone(result['conversation']['output_tokens'])

    def test_observe_policy_does_not_block_and_other_projects_are_untouched(self):
        self.cfg['mode'] = 'observe'
        self.policy_path.write_text(json.dumps(self.cfg))
        self.model('r1')
        self.model('r2')
        self.assertNotIn('continue', self.hook('Stop', stop_hook_active=True)[0])
        self.assertNotIn('decision', self.hook('UserPromptSubmit', prompt='Continue')[0])
        self.assertEqual(self.hook('SessionStart', cwd=str(self.root.parent)), ({}, None))

    def test_missing_attempt_identity_is_error_not_guessed_from_turn(self):
        with self.assertRaisesRegex(ValueError, 'nonempty text'):
            self.hook('PostModelRequest', token_usage=None)

    def test_deploy_additive_idempotent_preserves_existing_trust_inputs(self):
        hooks = self.root / 'hooks.json'
        original = {'hooks': {'PreToolUse': [{'hooks': [{'type': 'command', 'command': 'existing guard'}]}]}}
        hooks.write_text(json.dumps(original))
        first = install(self.root / 'runtime', hooks, self.enrollment_path, sys.executable)
        second = install(self.root / 'runtime', hooks, self.enrollment_path, sys.executable)
        self.assertTrue(first['changed'])
        self.assertFalse(second['changed'])
        self.assertEqual(json.loads(hooks.read_text())['hooks']['PreToolUse'][0], original['hooks']['PreToolUse'][0])
        self.assertFalse((self.root / 'config.toml').exists())

    def test_registered_isolated_python_command_executes_and_reports_errors(self):
        hooks = self.root / 'hooks.json'
        installed = install(self.root / 'runtime', hooks, self.enrollment_path, sys.executable)
        script = Path(installed['runtime']) / 'codex_host.py'
        command = [sys.executable, '-I', str(script), '--enrollment', str(self.enrollment_path)]
        payload = {'hook_event_name': 'PostModelRequest', 'session_id': 'thread',
                   'thread_id': 'thread', 'cwd': str(self.root), 'turn_id': 'turn',
                   'request_id': 'request', 'attempt_number': 1, 'kind': 'sampling',
                   'status': 'completed', 'token_usage': {'input_tokens': 1000, 'output_tokens': 20}}
        options = {'creationflags': subprocess.CREATE_NO_WINDOW} if os.name == 'nt' else {}
        # Fixed fixture argv; the payload is stdin, never executable command text.
        result = subprocess.run(command, input=json.dumps(payload), text=True, capture_output=True,  # nosec B603
                                timeout=10, check=True, **options)
        self.assertEqual(json.loads(result.stdout), {})
        payload.pop('request_id')
        failed = subprocess.run(command, input=json.dumps(payload), text=True, capture_output=True,  # nosec B603
                                timeout=10, check=True, **options)
        self.assertIn('lifecycle error', json.loads(failed.stdout)['systemMessage'])
        prompt = {'hook_event_name': 'UserPromptSubmit', 'session_id': 'thread', 'cwd': str(self.root),
                  'turn_id': 'next-turn', 'prompt': 'Continue'}
        blocked = subprocess.run(command, input=json.dumps(prompt), text=True, capture_output=True,  # nosec B603
                                 timeout=10, check=True, **options)
        self.assertEqual(json.loads(blocked.stdout)['decision'], 'block')


if __name__ == '__main__':
    unittest.main()
