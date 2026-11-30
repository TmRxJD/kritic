"""Opt-in, host-neutral lifecycle gate. No model, shell, launch or ownership authority.

The host submits normalized events before starting another turn. SQLite commits
events and derived state together. Replaying an event returns its original result;
changing its payload is rejected. Never infer freshness from filenames or time.
"""
import argparse
from contextlib import closing
import hashlib
import json
from pathlib import Path
import sqlite3
import sys

LIMITS = {
    'model_responses': 128, 'tool_calls': 512, 'output_tokens': 100_000,
}


def digest(value):
    return hashlib.sha256(json.dumps(value, sort_keys=True, separators=(',', ':')).encode()).hexdigest()


def exact(value, required, optional=()):
    if not isinstance(value, dict) or not set(required) <= value.keys() or value.keys() - set(required) - set(optional):
        raise ValueError('Missing or unknown contract fields')


def nonempty(value):
    if not isinstance(value, str) or not value.strip() or len(value) > 4096:
        raise ValueError('Expected bounded nonempty text')
    return value


def number(value):
    if type(value) is not int or not 0 <= value <= 2**53:
        raise ValueError('Expected nonnegative integer counter <= 2^53')
    return value


def pin(reference):
    exact(reference, ('path', 'sha256'))
    path = Path(nonempty(reference['path']))
    if not path.is_absolute() or not path.is_file() or path.stat().st_size > 4_194_304:
        raise ValueError('Evidence requires an existing absolute file <= 4 MiB')
    raw = path.read_bytes()
    if hashlib.sha256(raw).hexdigest() != reference['sha256']:
        raise ValueError('Stale evidence hash')
    return json.loads(raw)


def policy(value):
    exact(value, ('version', 'mode', 'authorization', 'conversation_limits'),
          ('context_limit_tokens', 'warning_fraction', 'controller_id'))
    if type(value['version']) is not int or value['version'] != 1 or value['mode'] not in ('observe', 'enforce'):
        raise ValueError('Expected policy v1 and observe/enforce mode')
    nonempty(value['authorization'])
    limits = value['conversation_limits']
    exact(limits, (), LIMITS)
    if not limits or any(number(n) == 0 for n in limits.values()):
        raise ValueError('At least one positive conversation limit is required')
    warning = value.get('warning_fraction', .75)
    if type(warning) not in (int, float) or not 0 < warning < 1:
        raise ValueError('warning_fraction must be between zero and one')
    if 'context_limit_tokens' in value and number(value['context_limit_tokens']) == 0:
        raise ValueError('Context limit must be positive')
    return value


def evaluate(state, cfg):
    triggers, warnings, unknown = [], [], []
    for key, limit in cfg['conversation_limits'].items():
        actual = state['conversation'].get(key)
        if actual is None:
            unknown.append(key)
        elif actual >= limit:
            triggers.append('conversation:' + key)
        elif actual >= limit * cfg.get('warning_fraction', .75):
            warnings.append('conversation:' + key)
    if 'context_limit_tokens' in cfg:
        actual = state['context_tokens']
        if actual is None:
            unknown.append('context_tokens')
        elif actual >= cfg['context_limit_tokens']:
            triggers.append('context:input_tokens')
    if state.get('coverage_gaps'):
        unknown.append('host_event_coverage')
    return triggers, warnings, unknown


def verify_originals(report):
    references = report.get('resume_pins', [])
    if not references or len(references) > 2048:
        raise ValueError('Checkpoint lacks bounded original evidence pins')
    remaining = 128_000_000
    for reference in references:
        path = Path(reference['path'])
        if not path.is_absolute() or not path.is_file():
            raise ValueError('Checkpoint original evidence is missing')
        hashed = hashlib.sha256()
        with path.open('rb') as source:
            while chunk := source.read(65536):
                remaining -= len(chunk)
                if remaining < 0:
                    raise ValueError('Checkpoint original evidence exceeds 128 MB')
                hashed.update(chunk)
        if hashed.hexdigest() != reference['sha256']:
            raise ValueError('Checkpoint original evidence changed')


def apply(state, event, cfg, source_state=None):
    kind = event['kind']
    data = event['data']
    if kind == 'coverage_gap':
        exact(data, ('reason',))
        reason = nonempty(data['reason'])
        gaps = state.setdefault('coverage_gaps', [])
        if reason not in gaps:
            if len(gaps) >= 16:
                raise ValueError('Coverage issue journal capacity reached; inspect retained errors')
            gaps.append(reason)
    elif kind == 'model_response':
        exact(data, ('response_id', 'tool_calls'), ('input_tokens', 'output_tokens', 'context_kind'))
        if data.get('context_kind', 'task') not in ('task', 'maintenance'):
            raise ValueError('Unknown model-response context kind')
        response_id = nonempty(data['response_id'])
        fingerprint = digest(data)
        previous = state['responses'].get(response_id)
        if previous and previous != fingerprint:
            raise ValueError('Same response ID has conflicting telemetry')
        if not previous:
            state.pop('checkpoint', None)
            state['responses'][response_id] = fingerprint
            state['conversation']['model_responses'] += 1
            state['conversation']['tool_calls'] += number(data['tool_calls'])
            output = data.get('output_tokens')
            if output is None or state['conversation']['output_tokens'] is None:
                state['conversation']['output_tokens'] = None
            else:
                state['conversation']['output_tokens'] += number(output)
            if data.get('context_kind', 'task') == 'task':
                state['context_tokens'] = number(data['input_tokens']) if 'input_tokens' in data else None
            state['boundary'] = False
    elif kind == 'tool_call':
        exact(data, ('tool_id', 'tool_name'))
        tool_id = nonempty(data['tool_id'])
        nonempty(data['tool_name'])
        tools = state.setdefault('tools', {})
        if tool_id in tools and tools[tool_id] != data['tool_name']:
            raise ValueError('Conflicting tool identity')
        if tool_id not in tools:
            if len(tools) >= 20000:
                raise ValueError('Tool journal capacity reached; preserve state and use recovery')
            tools[tool_id] = data['tool_name']
            state['conversation']['tool_calls'] += 1
            state['boundary'] = False
            state.pop('checkpoint', None)
    elif kind == 'user_input':
        exact(data, ('source',))
        pin(data['source'])
        state.pop('checkpoint', None)
        state['boundary'] = False
        state['task_state'] = 'active'
    elif kind == 'compaction':
        exact(data, ('input_tokens',))
        state['context_tokens'] = number(data['input_tokens']) if data['input_tokens'] is not None else None
        # Compaction can relieve context pressure, never a conversation budget.
    elif kind == 'turn_complete':
        exact(data, ('task_state',))
        if data['task_state'] not in ('active', 'complete', 'unknown'):
            raise ValueError('Unknown task state')
        state['boundary'] = True
        state['task_state'] = data['task_state']
    elif kind == 'checkpoint':
        exact(data, ('report', 'ledger'))
        report, ledger = pin(data['report']), pin(data['ledger'])
        if not state['boundary'] or report.get('status') != 'covered' or not report.get('ready_for_controller_review'):
            raise ValueError('Checkpoint requires a covered full handoff report and observed turn boundary')
        if report.get('source_session_id') != event['session_id'] or ledger.get('task_id') != event['task_id']:
            raise ValueError('Checkpoint belongs to another session or task')
        if report.get('ledger_sha256') != data['ledger']['sha256'] or not report.get('required_ledger_acknowledgements'):
            raise ValueError('Checkpoint must include protected ledger content acknowledgements')
        # Recheck every original evidence pin, not just the caller-provided covered flag.
        verify_originals(report)
        previous = state.get('ledger')
        cursor = data['ledger']
        seen = set()
        while previous and cursor != previous:
            if cursor['sha256'] in seen or len(seen) >= 32:
                raise ValueError('Ledger lineage is cyclic or too deep')
            seen.add(cursor['sha256'])
            candidate = pin(cursor)
            cursor = candidate.get('previous')
            if not cursor:
                raise ValueError('Checkpoint reset protected task ledger history')
        state['ledger'] = data['ledger']
        state['checkpoint'] = data
    elif kind == 'launch_intent':
        exact(data, ('controller_id',))
        if cfg['mode'] != 'enforce' or not cfg.get('controller_id') or data['controller_id'] != cfg['controller_id']:
            raise ValueError('Fresh-session controller is not explicitly enrolled')
        if not state['due'] or not state['boundary'] or not state.get('checkpoint') or state['task_state'] != 'active':
            raise ValueError('Launch requires pending rotation, active task, boundary and verified checkpoint')
        if not state.get('launch'):
            state['launch'] = {'intent_id': digest(state['checkpoint']), 'status': 'unknown'}
        # Persist intent before the host launches. Unknown intent is reconciled, never retried.
    elif kind == 'launch_receipt':
        exact(data, ('intent_id', 'successor_session_id', 'receipt'))
        launch = state.get('launch')
        receipt = pin(data['receipt'])
        successor = nonempty(data['successor_session_id'])
        if not launch or launch['intent_id'] != data['intent_id'] or successor == event['session_id']:
            raise ValueError('Launch receipt does not match the pending fresh-session intent')
        if not state.get('checkpoint') or digest(state['checkpoint']) != launch['intent_id']:
            raise ValueError('Launch checkpoint changed; reconcile the existing launch before proceeding')
        if receipt != {'intent_id': launch['intent_id'], 'successor_session_id': successor, 'controller_id': cfg.get('controller_id')}:
            raise ValueError('Controller receipt content mismatch')
        if launch.get('successor_session_id', successor) != successor:
            raise ValueError('Intent already bound to another successor; reconcile instead of launching again')
        launch.update(status='started', successor_session_id=successor, receipt=data['receipt'])
    elif kind == 'successor_ack':
        exact(data, ('source_session_id', 'ledger_acknowledgements', 'report_sha256'))
        launch = source_state.get('launch') if source_state else None
        checkpoint = source_state.get('checkpoint') if source_state else None
        if not launch or launch['status'] not in ('started', 'acknowledged') or launch['successor_session_id'] != event['session_id']:
            raise ValueError('Only the bound started successor can acknowledge')
        if not checkpoint or digest(checkpoint) != launch['intent_id']:
            raise ValueError('Checkpoint invalidated by subsequent activity')
        report = pin(checkpoint['report'])
        pin(checkpoint['ledger'])
        verify_originals(report)
        if state.get('ledger') != checkpoint['ledger']:
            raise ValueError('Task ledger advanced after this launch; reconcile current task state')
        if data['report_sha256'] != checkpoint['report']['sha256'] or data['ledger_acknowledgements'] != report['required_ledger_acknowledgements']:
            raise ValueError('Successor omitted or changed protected task context')
        launch['status'] = 'acknowledged'
        state['resume_required'] = False
        # This acknowledgement never transfers writer ownership. Existing coordinator must accept.
    elif kind not in ('before_turn', 'status'):
        raise ValueError('Unsupported event kind')
    elif data:
        raise ValueError('Status/before_turn have no data fields')


def process(db_path, cfg, event):
    cfg = policy(cfg)
    exact(event, ('event_id', 'session_id', 'task_id', 'kind', 'data'))
    if not isinstance(event['data'], dict):
        raise ValueError('Event data must be an object')
    for key in ('event_id', 'session_id', 'task_id', 'kind'):
        nonempty(event[key])
    if len(json.dumps(event)) > 65_536:
        raise ValueError('Event exceeds 64 KiB')
    db_path = Path(db_path)
    db_path.parent.mkdir(parents=True, exist_ok=True)
    with closing(sqlite3.connect(db_path, timeout=5)) as db, db:
        db.execute('PRAGMA synchronous=FULL')
        db.execute('CREATE TABLE IF NOT EXISTS sessions (id TEXT PRIMARY KEY, task TEXT, config TEXT, state TEXT)')
        db.execute('CREATE TABLE IF NOT EXISTS events (session TEXT, id TEXT, fingerprint TEXT, result TEXT, PRIMARY KEY(session,id))')
        db.execute('CREATE TABLE IF NOT EXISTS task_heads (task TEXT PRIMARY KEY, ledger TEXT)')
        db.execute('BEGIN IMMEDIATE')
        old = db.execute('SELECT * FROM events WHERE session=? AND id=?', (event['session_id'], event['event_id'])).fetchone()
        fingerprint = digest(event)
        if old:
            if old[2] != fingerprint:
                raise ValueError('Event ID reused with changed payload')
            if event['kind'] in ('before_turn', 'status'):
                raise ValueError('Observation requires a fresh event ID; never reuse an old allow decision')
            return json.loads(old[3])
        row = db.execute('SELECT task,config,state FROM sessions WHERE id=?', (event['session_id'],)).fetchone()
        if row:
            if row[0] != event['task_id'] or row[1] != digest(cfg):
                raise ValueError('Session task/policy changed; explicit migration required')
            state = json.loads(row[2])
        else:
            state = {'conversation': {'model_responses': 0, 'tool_calls': 0, 'output_tokens': 0},
                     'context_tokens': None, 'responses': {}, 'boundary': False, 'task_state': 'active', 'due': False}
        head = db.execute('SELECT ledger FROM task_heads WHERE task=?', (event['task_id'],)).fetchone()
        if head:
            state['ledger'] = json.loads(head[0])
            if not row:
                state['resume_required'] = True
        source_state = None
        if event['kind'] == 'successor_ack':
            source_id = event['data'].get('source_session_id')
            source_row = db.execute('SELECT task,state FROM sessions WHERE id=?', (source_id,)).fetchone()
            if not source_row or source_row[0] != event['task_id']:
                raise ValueError('Unknown or mismatched source task')
            source_state = json.loads(source_row[1])
        if len(state['responses']) >= 20_000 and event['kind'] == 'model_response':
            raise ValueError('Response journal capacity reached; preserve state and use recovery')
        apply(state, event, cfg, source_state)
        if source_state:
            db.execute('UPDATE sessions SET state=? WHERE id=?', (json.dumps(source_state), source_id))
        if event['kind'] == 'checkpoint':
            db.execute('INSERT OR REPLACE INTO task_heads VALUES (?,?)', (event['task_id'], json.dumps(state['ledger'])))
        triggers, warnings, unknown = evaluate(state, cfg)
        state['conversation_due'] = state.get('conversation_due', False) or any(
            trigger.startswith('conversation:') for trigger in triggers)
        state['due'] = state['conversation_due'] or any(trigger.startswith('context:') for trigger in triggers)
        blocked = (cfg['mode'] == 'enforce' and event['kind'] == 'before_turn'
                   and (bool(state.get('launch')) or (state['task_state'] != 'complete'
                        and (state['due'] or bool(unknown) or state.get('resume_required', False)))))
        result = {'decision': 'block' if blocked else 'allow', 'rotation_due': state['due'],
                  'triggers': triggers, 'warnings': warnings, 'unknown_metrics': unknown,
                  'conversation': state['conversation'], 'context_tokens': state['context_tokens'],
                  'coverage_gaps': state.get('coverage_gaps', []),
                  'launch': state.get('launch'), 'writer_ownership_transferred': False,
                  'next_action': 'Reconcile unknown launch; never replay' if state.get('launch', {}).get('status') == 'unknown'
                      else 'Prepare pinned task ledger/handoff; recovery calls remain available' if blocked else 'Continue',
                  'coverage': 'Only normalized host events supplied; no native hook coverage inferred'}
        db.execute('INSERT OR REPLACE INTO sessions VALUES (?,?,?,?)',
                   (event['session_id'], event['task_id'], digest(cfg), json.dumps(state)))
        db.execute('INSERT INTO events VALUES (?,?,?,?)', (event['session_id'], event['event_id'], fingerprint, json.dumps(result)))
        return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--policy', required=True, type=Path)
    parser.add_argument('--database', required=True, type=Path)
    args = parser.parse_args()
    try:
        result = process(args.database, json.loads(args.policy.read_text()), json.load(sys.stdin))
        print(json.dumps(result, separators=(',', ':')))
        return 2 if result['decision'] == 'block' else 0
    except (ValueError, OSError, sqlite3.Error) as error:
        print(json.dumps({'decision': 'error', 'error': str(error), 'recovery_available': True}))
        return 1


if __name__ == '__main__':
    sys.exit(main())
