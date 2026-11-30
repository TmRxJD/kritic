"""Codex native hooks: local accounting and boundary control, never a model-request blocker."""
import argparse
from contextlib import closing
import hashlib
import json
from pathlib import Path
import sqlite3
import sys
import uuid

# -I deliberately omits the script directory. Import only this verified runtime's siblings.
sys.path.insert(0, str(Path(__file__).resolve().parent))
from lifecycle import exact, nonempty, number, policy, process

EVENTS = ('SessionStart', 'UserPromptSubmit', 'PostModelRequest', 'PreToolUse',
          'Stop', 'PostCompact')


def read_json(path, limit=1_048_576):
    with Path(path).open('rb') as source:
        raw = source.read(limit + 1)
    if len(raw) > limit:
        raise ValueError('Native integration configuration exceeds its size limit')
    return json.loads(raw)


def selected(enrollment, cwd):
    exact(enrollment, ('version', 'projects'))
    if enrollment['version'] != 1 or not isinstance(enrollment['projects'], list) or len(enrollment['projects']) > 64:
        raise ValueError('Expected enrollment v1 with at most 64 projects')
    actual = Path(nonempty(cwd)).resolve(strict=True)
    matches = []
    for project in enrollment['projects']:
        exact(project, ('root', 'task_id', 'policy', 'database', 'evidence'))
        for key in ('root', 'policy', 'database', 'evidence'):
            if not Path(nonempty(project[key])).is_absolute():
                raise ValueError('Enrollment paths must be absolute')
        nonempty(project['task_id'])
        root = Path(project['root']).resolve(strict=True)
        if actual == root or actual.is_relative_to(root):
            matches.append((len(root.parts), project))
    if not matches:
        return None
    matches.sort(key=lambda item: item[0], reverse=True)
    if len(matches) > 1 and matches[0][0] == matches[1][0]:
        raise ValueError('Ambiguous project enrollment')
    return matches[0][1]


def persist(directory, value):
    raw = json.dumps(value, sort_keys=True, separators=(',', ':')).encode()
    sha = hashlib.sha256(raw).hexdigest()
    directory = Path(directory)
    directory.mkdir(parents=True, exist_ok=True)
    path = directory / (sha + '.json')
    try:
        with path.open('xb') as stream:
            stream.write(raw)
            stream.flush()
            import os
            os.fsync(stream.fileno())
    except FileExistsError:
        if path.read_bytes() != raw:
            raise ValueError('Native event evidence changed')
    return {'path': str(path.resolve()), 'sha256': sha}


def observe_start(database, session, payload):
    """First attachment is not evidence of a fresh conversation or a zero history."""
    path = Path(database)
    path.parent.mkdir(parents=True, exist_ok=True)
    with closing(sqlite3.connect(path, timeout=5)) as db, db:
        db.execute('CREATE TABLE IF NOT EXISTS codex_starts (session TEXT PRIMARY KEY, from_start INTEGER NOT NULL)')
        db.execute('BEGIN IMMEDIATE')
        db.execute('INSERT OR IGNORE INTO codex_starts VALUES (?,?)', (session,
            int(payload['hook_event_name'] == 'SessionStart' and payload.get('source') == 'startup')))
        return bool(db.execute('SELECT from_start FROM codex_starts WHERE session=?', (session,)).fetchone()[0])


def handle(payload, enrollment, enrollment_path=None):
    if not isinstance(payload, dict):
        raise ValueError('Native hook input must be an object')
    event = payload.get('hook_event_name')
    if event not in EVENTS:
        raise ValueError('Unsupported native hook event')
    project = selected(enrollment, payload.get('cwd'))
    if project is None:
        return {}, None
    # New model hooks distinguish issuing thread from shared session. Do not merge children.
    session = nonempty(payload.get('thread_id') or payload.get('session_id'))
    cfg = policy(read_json(project['policy']))
    retained_fields = ('hook_event_name', 'session_id', 'thread_id', 'agent_id', 'turn_id',
                       'cwd', 'request_id', 'attempt_number', 'kind', 'status', 'token_usage',
                       'tool_use_id', 'tool_name', 'stop_hook_active', 'source', 'trigger')
    retained = {key: payload[key] for key in retained_fields if key in payload}
    if event == 'UserPromptSubmit':
        retained['prompt'] = payload.get('prompt')
    # Do not duplicate tool arguments, credentials or large outputs into the telemetry journal.
    evidence = persist(Path(project['evidence']) / hashlib.sha256(session.encode()).hexdigest(), retained)
    base = {'session_id': session, 'task_id': project['task_id']}

    def submit(kind, data, event_id=None):
        return process(project['database'], cfg, dict(base, kind=kind, data=data,
            event_id=event_id or str(uuid.uuid4())))

    if not observe_start(project['database'], session, payload):
        submit('coverage_gap', {'reason': 'Native observer attached after startup or without a fresh-start event; earlier conversation history is unknown'},
               'native-start-coverage:' + session)

    identity = event + ':' + evidence['sha256']
    result = None
    if event == 'PostModelRequest':
        request = nonempty(payload.get('request_id'))
        attempt = number(payload.get('attempt_number'))
        if attempt < 1 or payload.get('status') not in ('completed', 'failed', 'cancelled'):
            raise ValueError('Native model event requires attempt number and known status')
        kind = payload.get('kind')
        if kind not in ('sampling', 'foreground_compaction', 'background_compaction'):
            raise ValueError('Unsupported native sampling kind')
        data = {'response_id': request + ':' + str(attempt), 'tool_calls': 0,
                'context_kind': 'task' if kind == 'sampling' else 'maintenance'}
        usage = payload.get('token_usage')
        if usage is not None:
            if not isinstance(usage, dict):
                raise ValueError('Native token_usage must be an object or null')
            for key in ('input_tokens', 'output_tokens'):
                if key in usage:
                    data[key] = number(usage[key])
        result = submit('model_response', data, 'model:' + request + ':' + str(attempt))
    elif event == 'PreToolUse':
        tool_id = nonempty(payload.get('tool_use_id'))
        result = submit('tool_call', {'tool_id': tool_id, 'tool_name': nonempty(payload.get('tool_name'))}, 'tool:' + tool_id)
    elif event == 'UserPromptSubmit':
        nonempty(payload.get('turn_id'))
        if not isinstance(payload.get('prompt'), str):
            raise ValueError('Native user prompt is missing')
        submit('user_input', {'source': evidence}, identity)
        result = submit('before_turn', {})
        if result['decision'] == 'block':
            return {'decision': 'block', 'reason': notice(result, project, session, enrollment_path)}, result
    elif event == 'Stop':
        nonempty(payload.get('turn_id'))
        if type(payload.get('stop_hook_active')) is not bool:
            raise ValueError('Stop requires native stop_hook_active')
        # Stop means observed boundary, not proof of semantic task completion.
        # Native Stop has no occurrence ID; identical payload can occur after more work.
        # This is a fresh observation, never permission cached from an earlier Stop.
        result = submit('turn_complete', {'task_state': 'unknown'})
        if result['rotation_due'] or result['warnings']:
            output = {'systemMessage': notice(result, project, session, enrollment_path)}
            if cfg['mode'] == 'enforce' and result['rotation_due']:
                # decision:block here creates MORE inference. Never use it for rollover.
                output.update({'continue': False, 'stopReason': 'Kritic conversation budget reached'})
            return output, result
    elif event == 'PostCompact':
        result = submit('compaction', {'input_tokens': None})
    else:
        result = submit('status', {})
    # Model/tool hooks are diagnostic. Quiet success avoids injecting metrics every call.
    return {}, result


def notice(result, project, session, enrollment_path):
    command = ['python', '-I', str(Path(__file__).resolve()), '--status', '--enrollment',
               str(enrollment_path) if enrollment_path else 'Use the installed enrollment path',
               '--session', session, '--cwd', project['root']]
    return ('Kritic session lifecycle: ' + ', '.join(result['triggers'] or result['warnings'] or result['unknown_metrics'] or ['protected continuation acknowledgement required'])
            + '. Conversation counters survive compaction. Finish/checkpoint current work; do not reset the journal.'
            + ' Status/recovery CLI argv: ' + json.dumps(command)
            + '. No automatic fresh-session launcher is enrolled.')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--enrollment', type=Path, required=True)
    parser.add_argument('--status', action='store_true')
    parser.add_argument('--session')
    parser.add_argument('--cwd')
    args = parser.parse_args()
    payload = {}
    known_mode = None
    project = None
    try:
        enrollment = read_json(args.enrollment)
        if args.status:
            project = selected(enrollment, args.cwd)
            if not project:
                raise ValueError('Project is not enrolled')
            result = process(project['database'], policy(read_json(project['policy'])),
                {'event_id': str(uuid.uuid4()), 'session_id': nonempty(args.session),
                 'task_id': project['task_id'], 'kind': 'status', 'data': {}})
            print(json.dumps(result))
            return 0
        raw = sys.stdin.buffer.read(1_048_577)
        if len(raw) > 1_048_576:
            raise ValueError('Native hook payload exceeds 1 MiB')
        payload = json.loads(raw)
        project = selected(enrollment, payload.get('cwd')) if isinstance(payload, dict) else None
        if project:
            known_mode = policy(read_json(project['policy']))['mode']
        output, _ = handle(payload, enrollment, args.enrollment)
        print(json.dumps(output, separators=(',', ':')))
        return 0
    except (ValueError, OSError, sqlite3.Error) as error:
        # Exit 2 from Stop would force a continuation, so never use it for errors.
        message = 'Kritic Codex lifecycle error: ' + str(error)
        if project and isinstance(payload, dict):
            try:
                session = nonempty(payload.get('thread_id') or payload.get('session_id'))
                process(project['database'], policy(read_json(project['policy'])),
                    {'event_id': str(uuid.uuid4()), 'session_id': session, 'task_id': project['task_id'],
                     'kind': 'coverage_gap', 'data': {'reason': message[:2000]}})
            except (ValueError, OSError, sqlite3.Error):
                message += '; coverage journal could not be updated'
        output = {'systemMessage': message}
        if known_mode == 'enforce' and payload.get('hook_event_name') == 'UserPromptSubmit':
            output.update(decision='block', reason=message)
        elif known_mode == 'enforce' and payload.get('hook_event_name') == 'Stop':
            output.update({'continue': False, 'stopReason': message})
        print(json.dumps(output))
        return 0


if __name__ == '__main__':
    sys.exit(main())
