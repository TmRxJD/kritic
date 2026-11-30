import hashlib
import json
from pathlib import Path
import tempfile
import unittest
from lifecycle import process


class LifecycleTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name)
        self.db = self.root / 'lifecycle.sqlite3'
        self.cfg = {'version': 1, 'mode': 'enforce', 'authorization': 'explicit test enrollment',
                    'conversation_limits': {'model_responses': 2}, 'controller_id': 'test-controller'}
        self.seq = 0

    def event(self, kind, data=None, **overrides):
        self.seq += 1
        return dict(dict(event_id=str(self.seq), session_id='source', task_id='task', kind=kind,
                    data=data or {}), **overrides)

    def run_event(self, kind, data=None):
        return process(self.db, self.cfg, self.event(kind, data))

    def response(self, name):
        return self.run_event('model_response', {'response_id': name, 'tool_calls': 1,
                                               'input_tokens': 243000, 'output_tokens': 100})

    def pinned(self, name, value):
        path = self.root / name
        raw = json.dumps(value).encode()
        path.write_bytes(raw)
        return {'path': str(path), 'sha256': hashlib.sha256(raw).hexdigest()}

    def checkpoint(self):
        ledger = self.pinned('ledger.json', {'task_id': 'task'})
        raw = self.pinned('original.json', {'role': 'user', 'text': 'Use current fixture'})
        report = self.pinned('report.json', {'status': 'covered', 'ready_for_controller_review': True,
            'source_session_id': 'source', 'ledger_sha256': ledger['sha256'],
            'required_ledger_acknowledgements': {'fixture': 'digest'}, 'resume_pins': [raw]})
        self.run_event('checkpoint', {'report': report, 'ledger': ledger})
        return report, ledger

    def test_compaction_does_not_reset_conversation_or_restart_mid_turn(self):
        self.response('one')
        result = self.response('two')
        self.assertTrue(result['rotation_due'])
        self.assertEqual(result['decision'], 'allow')
        self.run_event('compaction', {'input_tokens': 1000})
        result = self.run_event('before_turn')
        self.assertEqual(result['context_tokens'], 1000)
        self.assertEqual(result['conversation']['model_responses'], 2)
        self.assertEqual(result['decision'], 'block')
        self.assertEqual(self.run_event('status')['decision'], 'allow')

    def test_large_context_in_fresh_session_is_not_long_conversation(self):
        self.cfg['context_limit_tokens'] = 120000
        result = self.response('one')
        self.assertEqual(result['conversation']['model_responses'], 1)
        self.assertEqual(result['triggers'], ['context:input_tokens'])
        compacted = self.run_event('compaction', {'input_tokens': 1000})
        self.assertFalse(compacted['rotation_due'])
        self.assertEqual(compacted['conversation']['model_responses'], 1)

    def test_old_allow_observation_cannot_bypass_later_budget(self):
        observation = self.event('before_turn')
        self.assertEqual(process(self.db, self.cfg, observation)['decision'], 'allow')
        self.response('one')
        self.response('two')
        with self.assertRaisesRegex(ValueError, 'never reuse an old allow'):
            process(self.db, self.cfg, observation)

    def test_completed_task_does_not_continue_due_to_budget(self):
        self.response('one')
        self.response('two')
        self.run_event('turn_complete', {'task_state': 'complete'})
        self.assertEqual(self.run_event('before_turn')['decision'], 'allow')
        with self.assertRaisesRegex(ValueError, 'Launch requires'):
            self.run_event('launch_intent', {'controller_id': 'test-controller'})

    def test_event_replay_and_response_replay_do_not_charge_twice(self):
        event = self.event('model_response', {'response_id': 'one', 'tool_calls': 1, 'output_tokens': 100})
        a = process(self.db, self.cfg, event)
        self.assertEqual(process(self.db, self.cfg, event), a)
        self.assertEqual(process(self.db, self.cfg, dict(event, event_id='other')), a)
        with self.assertRaisesRegex(ValueError, 'changed payload'):
            process(self.db, self.cfg, dict(event, kind='status', data={}))

    def test_unknown_output_and_unknown_policy_fields_do_not_pass_silently(self):
        self.cfg['conversation_limits'] = {'output_tokens': 100}
        self.run_event('model_response', {'response_id': 'one', 'tool_calls': 0})
        self.assertEqual(self.run_event('before_turn')['decision'], 'block')
        self.cfg['invented'] = True
        with self.assertRaisesRegex(ValueError, 'unknown contract'):
            self.run_event('status')

    def test_unknown_launch_is_reconciled_after_restart_not_reissued(self):
        self.response('one')
        self.response('two')
        self.run_event('turn_complete', {'task_state': 'active'})
        report, ledger = self.checkpoint()
        intent = self.run_event('launch_intent', {'controller_id': 'test-controller'})['launch']
        repeated = self.run_event('launch_intent', {'controller_id': 'test-controller'})['launch']
        self.assertEqual(intent, repeated)
        receipt = self.pinned('receipt.json', {'intent_id': intent['intent_id'],
            'successor_session_id': 'successor', 'controller_id': 'test-controller'})
        self.run_event('launch_receipt', {'intent_id': intent['intent_id'],
            'successor_session_id': 'successor', 'receipt': receipt})
        with self.assertRaisesRegex(ValueError, 'omitted or changed'):
            process(self.db, self.cfg, self.event('successor_ack', {'source_session_id': 'source',
                'report_sha256': report['sha256'], 'ledger_acknowledgements': {}}, session_id='successor'))
        result = process(self.db, self.cfg, self.event('successor_ack', {'source_session_id': 'source',
            'report_sha256': report['sha256'], 'ledger_acknowledgements': {'fixture': 'digest'}}, session_id='successor'))
        self.assertEqual(self.run_event('status')['launch']['status'], 'acknowledged')
        self.assertFalse(result['writer_ownership_transferred'])
        self.assertEqual(self.run_event('before_turn')['decision'], 'block')
        resumed = process(self.db, self.cfg, self.event('before_turn', session_id='successor'))
        self.assertEqual(resumed['decision'], 'allow')
        self.assertEqual(resumed['conversation']['model_responses'], 0)

    def test_new_activity_invalidates_prepared_checkpoint(self):
        self.response('one')
        self.response('two')
        self.run_event('turn_complete', {'task_state': 'active'})
        self.checkpoint()
        self.response('three')
        self.run_event('turn_complete', {'task_state': 'active'})
        with self.assertRaisesRegex(ValueError, 'Launch requires'):
            self.run_event('launch_intent', {'controller_id': 'test-controller'})

    def test_new_tool_request_invalidates_boundary_and_checkpoint(self):
        self.response('one')
        self.response('two')
        self.run_event('turn_complete', {'task_state': 'active'})
        self.checkpoint()
        self.run_event('tool_call', {'tool_id': 'new-tool', 'tool_name': 'exec_command'})
        with self.assertRaisesRegex(ValueError, 'Launch requires'):
            self.run_event('launch_intent', {'controller_id': 'test-controller'})

    def test_observe_mode_does_not_block_or_launch(self):
        self.cfg['mode'] = 'observe'
        self.response('one')
        self.response('two')
        self.assertEqual(self.run_event('before_turn')['decision'], 'allow')
        with self.assertRaisesRegex(ValueError, 'not explicitly enrolled'):
            self.run_event('launch_intent', {'controller_id': 'test-controller'})

    def test_new_user_task_reopens_completed_session_without_resetting_budget(self):
        self.response('one')
        self.response('two')
        self.run_event('turn_complete', {'task_state': 'complete'})
        self.run_event('user_input', {'source': self.pinned('user.json', {'text': 'Continue work'})})
        self.assertEqual(self.run_event('before_turn')['decision'], 'block')

    def test_new_session_cannot_reset_protected_task_ledger(self):
        self.response('one')
        self.response('two')
        self.run_event('turn_complete', {'task_state': 'active'})
        self.checkpoint()
        result = process(self.db, self.cfg, self.event('before_turn', session_id='fresh'))
        self.assertEqual(result['decision'], 'block')
        # A replacement root cannot inherit the prior task's protected history.
        ledger = self.pinned('replacement.json', {'task_id': 'task', 'generation': 1})
        original = self.pinned('original2.json', {'text': 'different'})
        report = self.pinned('report2.json', {'status': 'covered', 'ready_for_controller_review': True,
            'source_session_id': 'fresh', 'ledger_sha256': ledger['sha256'],
            'required_ledger_acknowledgements': {'different': 'digest'}, 'resume_pins': [original]})
        process(self.db, self.cfg, self.event('turn_complete', {'task_state': 'active'}, session_id='fresh'))
        with self.assertRaisesRegex(ValueError, 'reset protected task ledger'):
            process(self.db, self.cfg, self.event('checkpoint', {'report': report, 'ledger': ledger}, session_id='fresh'))

    def test_old_launch_receipt_cannot_bind_a_changed_checkpoint(self):
        self.response('one')
        self.response('two')
        self.run_event('turn_complete', {'task_state': 'active'})
        self.checkpoint()
        intent = self.run_event('launch_intent', {'controller_id': 'test-controller'})['launch']
        self.run_event('user_input', {'source': self.pinned('newuser.json', {'text': 'Changed requirement'})})
        receipt = self.pinned('receipt.json', {'intent_id': intent['intent_id'],
            'successor_session_id': 'successor', 'controller_id': 'test-controller'})
        with self.assertRaisesRegex(ValueError, 'checkpoint changed'):
            self.run_event('launch_receipt', {'intent_id': intent['intent_id'],
                'successor_session_id': 'successor', 'receipt': receipt})


if __name__ == '__main__':
    unittest.main()
