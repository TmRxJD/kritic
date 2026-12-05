"""Codex native hooks: local accounting and boundary control, never a model-request blocker."""
import argparse
from contextlib import closing
import hashlib
import json
import os
import re
from pathlib import Path
import sqlite3
import sys
import uuid

# -I deliberately omits the script directory. Import only this verified runtime's siblings.
sys.path.insert(0, str(Path(__file__).resolve().parent))
from lifecycle import digest, exact, nonempty, number, policy, process

EVENTS = ('SessionStart', 'UserPromptSubmit', 'PostModelRequest', 'PreToolUse',
          'PostToolUse', 'Stop', 'SubagentStop', 'PostCompact')
FOCUS_EVENTS = ('UserPromptSubmit', 'PreToolUse', 'PostToolUse', 'Stop', 'SubagentStop')

FOCUS_ADVICE = {
    'unchanged_validation': 'Identify the missing acceptance evidence and run the check that can produce it.',
    'repeated_failed_attempt': 'Compare the retained reproduction and one check that discriminates between the remaining hypotheses.',
    'repeated_denial': 'Identify the authoritative gate, owner and the evidence needed to change its result.',
    'proven_blocker': 'Preserve the gate evidence and route the blocker to its owner.',
    'applicable_feedback': 'Review the scoped user feedback and check what would demonstrate that it was addressed.',
}


def tool_basename(name):
    return name.rsplit('__', 1)[-1].rsplit('.', 1)[-1]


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
        exact(project, ('root', 'task_id', 'policy', 'database', 'evidence'), ('focus',))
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
    # Model telemetry has a thread_id. Native command hooks identify a
    # thread-spawned subagent via agent_id and share the root's session_id.
    native = focus_identity(payload)
    session = native[0] if native else nonempty(payload.get('thread_id') or payload.get('session_id'))
    cfg = policy(read_json(project['policy']))
    try:
        focus = focus_enrollment(project, native)
    except (ValueError, OSError):
        focus = None
    if event == 'PostToolUse':
        if focus:
            try:
                observed = focus_tool_observation(focus, payload)
                if observed:
                    focus_record(project, focus, 'tool:' + nonempty(payload.get('tool_use_id')), observed)
            except (ValueError, OSError, sqlite3.Error) as error:
                return {}, {'focus_gap': str(error)[:240]}
        return {}, None
    retained_fields = ('hook_event_name', 'session_id', 'thread_id', 'agent_id', 'agent_type', 'turn_id',
                       'cwd', 'request_id', 'attempt_number', 'kind', 'status', 'token_usage',
                       'tool_use_id', 'tool_name', 'stop_hook_active', 'source', 'trigger')
    retained = {key: payload[key] for key in retained_fields if key in payload}
    if event == 'UserPromptSubmit':
        retained['prompt'] = payload.get('prompt')
    if focus and event in ('UserPromptSubmit', 'Stop', 'SubagentStop'):
        retained['focus_scope'] = focus['scope']
    if event == 'SubagentStop' and not focus:
        return {}, None
    # Do not duplicate tool arguments, credentials or large outputs into the telemetry journal.
    evidence = persist(Path(project['evidence']) / hashlib.sha256(session.encode()).hexdigest(), retained)
    if event == 'SubagentStop':
        # An observation only. Never run the root lifecycle gate for a child Stop.
        return {}, observe_focus_boundary(payload, project, evidence, native, focus)
    base = {'session_id': session, 'task_id': project['task_id']}

    def submit(kind, data, event_id=None):
        return process(project['database'], cfg, dict(base, kind=kind, data=data,
            event_id=event_id or str(uuid.uuid4())))

    if not observe_start(project['database'], session, payload):
        submit('coverage_gap', {'reason': 'Native observer attached after startup or without a fresh-start event; earlier conversation history is unknown'},
               'native-start-coverage:' + session)

    identity = event + ':' + evidence['sha256']
    result = None
    focus_gap = None
    if focus and event == 'UserPromptSubmit':
        try:
            receipt = focus_receipt(project, evidence)
            focus_record(project, focus, 'human:' + nonempty(payload.get('turn_id')),
                         {'kind': 'human_turn', 'receipt': receipt})
        except (ValueError, OSError, sqlite3.Error) as error:
            focus_gap = str(error)[:240]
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
        result.update(observe_focus_boundary(payload, project, evidence, native, focus))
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
    if focus and event == 'PreToolUse':
        try:
            notice_output = focus_before_tool(project, focus, payload)
            if notice_output:
                return notice_output, result
        except (ValueError, OSError, sqlite3.Error) as error:
            focus_gap = str(error)[:240]
    if focus_gap and result is not None:
        result['focus_gap'] = focus_gap
    # Quiet success avoids injecting metrics on ordinary tool/model calls.
    return {}, result


def focus_path(root, value):
    raw = Path(nonempty(value))
    if raw.is_absolute() or raw.drive or any(part == '..' or ':' in part for part in raw.parts):
        raise ValueError('Focus paths must be workspace relative')
    target = (root / raw).resolve()
    if not target.is_relative_to(root):
        raise ValueError('Focus path escapes the enrolled project')
    return target


def focus_identity(payload):
    """Resolve the Codex 0.171 command hook identity without rewriting the input."""
    event = payload.get('hook_event_name')
    if event not in FOCUS_EVENTS or 'thread_id' in payload:
        return None
    # Session/agent IDs are host UUIDs. Disallow the namespace delimiter and
    # control characters while accepting bounded test and enrolled identifiers.
    def key(value):
        return isinstance(value, str) and re.fullmatch(r'[A-Za-z0-9_-]{1,128}', value)

    session, turn = payload.get('session_id'), payload.get('turn_id')
    if not key(session) or not key(turn):
        return None
    has_agent = 'agent_id' in payload or 'agent_type' in payload
    if not has_agent:
        return (session, 'root:' + session) if event != 'SubagentStop' and len(session) <= 123 else None
    agent, agent_type = payload.get('agent_id'), payload.get('agent_type')
    if (event == 'Stop' or not key(agent) or agent == session
            or not isinstance(agent_type, str) or not agent_type):
        return None
    actor = f'subagent:{session}:{agent}'
    return (agent, actor) if len(actor) <= 128 else None


def focus_enrollment(project, identity):
    value = project.get('focus')
    if value is None:
        return None
    exact(value, ('project', 'thread', 'actor', 'stream', 'notice'), ('validation', 'correction'))
    if identity != (value['thread'], value['actor']):
        return None
    root = Path(project['root']).resolve(strict=True)
    scope = {key: nonempty(value[key]) for key in ('project', 'thread', 'actor')}
    scope['task'] = project['task_id']
    stream, notice = (focus_path(root, value[key]) for key in ('stream', 'notice'))
    if stream == notice:
        raise ValueError('Focus stream and notice paths must differ')
    return {'scope': scope, 'root': root, 'stream': stream, 'notice': notice,
            'validation': value.get('validation', []), 'correction': value.get('correction')}


def focus_receipt(project, evidence):
    root = Path(project['root']).resolve(strict=True)
    source = Path(evidence['path']).resolve(strict=True)
    if not source.is_relative_to(root):
        raise ValueError('Focus receipt must be in the enrolled project')
    return {'path': source.relative_to(root).as_posix(), 'sha256': evidence['sha256']}


def focus_tool_observation(focus, payload):
    rules = focus['validation']
    if not isinstance(rules, list) or len(rules) > 16:
        raise ValueError('At most sixteen exact focus validation rules may be enrolled')
    name = payload.get('tool_name')
    raw_input = payload.get('tool_input')
    if name in ('write_stdin', 'wait_agent', 'wait_threads', 'wait') and isinstance(raw_input, dict):
        budget = raw_input.get('yield_time_ms', raw_input.get('timeout_ms'))
        interactive = bool(raw_input.get('chars'))
        if budget is not None and (type(budget) is not int or not 0 <= budget <= 300000):
            return None
        return ({'kind': 'tool_wait', 'tool': name, 'blocking_ms': budget,
                 'interactive': interactive}, None)
    if 'tool_response' not in payload:
        return None
    for rule in rules:
        exact(rule, ('tool', 'input_sha256', 'criterion', 'basis', 'excerpt'))
        if name != rule['tool'] or digest(raw_input) != rule['input_sha256']:
            continue
        exact(rule['basis'], ('path', 'sha256'))
        with focus_path(focus['root'], rule['basis']['path']).open('rb') as source:
            basis = source.read(65_537)
        if len(basis) > 65_536 or hashlib.sha256(basis).hexdigest() != rule['basis']['sha256']:
            return ({'kind': 'coverage_gap'}, None)
        excerpt = nonempty(rule['excerpt'])
        if len(excerpt) > 160 or any(ord(ch) < 32 for ch in excerpt):
            raise ValueError('Focus validation requires a bounded approved excerpt')
        return ({'kind': 'validation', 'criterion': nonempty(rule['criterion']),
                 'basis_sha256': rule['basis']['sha256'], 'check_sha256': rule['input_sha256'],
                 'result_sha256': digest(payload['tool_response']), 'independent_gate': None},
                excerpt)
    return None


def focus_tables(db):
    db.execute('CREATE TABLE IF NOT EXISTS focus_events (scope TEXT, id TEXT, seq INTEGER, end_bytes INTEGER, PRIMARY KEY(scope,id))')
    db.execute('CREATE INDEX IF NOT EXISTS focus_event_order ON focus_events(scope,seq DESC)')
    db.execute('CREATE TABLE IF NOT EXISTS focus_notices (scope TEXT, key TEXT, nonce_sha TEXT, turn TEXT, tool TEXT, ack TEXT, PRIMARY KEY(scope,key))')
    db.execute('CREATE TABLE IF NOT EXISTS focus_corrections (scope TEXT, key TEXT, source_path TEXT, source_sha TEXT, PRIMARY KEY(scope,key))')


def focus_record(project, focus, occurrence, observation):
    # Existing lifecycle database serializes producers. If a crash leaves file
    # bytes ahead of its committed cursor, refuse to append until reconciliation.
    observed, excerpt = observation if isinstance(observation, tuple) else (observation, None)
    scope = digest(focus['scope'])
    with closing(sqlite3.connect(project['database'], timeout=0.25)) as db, db:
        focus_tables(db)
        db.execute('BEGIN IMMEDIATE')
        if db.execute('SELECT 1 FROM focus_events WHERE scope=? AND id=?',(scope,occurrence)).fetchone():
            return
        previous = db.execute('SELECT seq,end_bytes FROM focus_events WHERE scope=? ORDER BY seq DESC LIMIT 1', (scope,)).fetchone()
        seq, end = previous or (0,0)
        if seq >= 16384 or end >= 4 * 1024 * 1024:
            raise ValueError('Focus observation journal reached its admitted limit')
        raw = (json.dumps(dict(version=1, scope=focus['scope'], sequence=seq+1,
                               id=occurrence, observed=observed, excerpt=excerpt),
                          separators=(',', ':')) + '\n').encode()
        if end + len(raw) > 4 * 1024 * 1024:
            raise ValueError('Focus observation journal would exceed its admitted limit')
        with focus['stream'].open('ab') as target:
            if target.tell() != end:
                raise ValueError('Focus stream and committed cursor differ; reconcile before append')
            target.write(raw)
            target.flush()
            os.fsync(target.fileno())
        db.execute('INSERT INTO focus_events VALUES (?,?,?,?)', (scope,occurrence,seq+1,end+len(raw)))


def read_focus_correction(focus, turn):
    correction = focus['correction']
    if correction is None:
        return None
    exact(correction, ('turn', 'source'))
    if nonempty(correction['turn']) != turn:
        return None
    source = correction['source']
    exact(source, ('path', 'sha256'))
    with focus_path(focus['root'], source['path']).open('rb') as receipt:
        raw = receipt.read(65_537)
    if len(raw) > 65_536 or hashlib.sha256(raw).hexdigest() != source['sha256']:
        raise ValueError('Focus correction source pin mismatch')

    # Accept only a completed native app user message. The opt-in enrollment
    # approves this occurrence for the destination already matched by the host.
    event = json.loads(raw)
    exact(event, ('type', 'payload'), ('timestamp', 'ordinal'))
    payload = event['payload']
    exact(payload, ('type', 'thread_id', 'turn_id', 'item'), ('started_at_ms', 'completed_at_ms'))
    item = payload['item']
    exact(item, ('type', 'id', 'content'), ('client_id',))
    if (event['type'], payload['type'], item['type']) != ('event_msg', 'item_completed', 'UserMessage'):
        raise ValueError('Focus correction requires a completed app user message')
    occurrence = [nonempty(payload['thread_id']), nonempty(payload['turn_id']), nonempty(item['id'])]
    content = item['content']
    if not isinstance(content, list) or len(content) != 1:
        raise ValueError('Focus correction requires one app text block')
    exact(content[0], ('type', 'text'), ('text_elements',))
    text = nonempty(content[0]['text'])
    if content[0]['type'] != 'text' or any(not char.isprintable() and char not in '\n\r\t' for char in text):
        raise ValueError('Focus correction requires printable app text')
    return digest({'app_correction': occurrence}), source, text


def claim_focus_delivery(db, scope, key, turn, tool_use):
    if db.execute('SELECT COUNT(*) FROM focus_notices WHERE scope=?', (scope,)).fetchone()[0] >= 256:
        return None
    nonce = uuid.uuid4().hex
    accepted = db.execute('INSERT OR IGNORE INTO focus_notices VALUES (?,?,?,?,?,NULL)',
                          (scope, key, hashlib.sha256(nonce.encode()).hexdigest(), turn, tool_use))
    return nonce if accepted.rowcount == 1 else None


def focus_context(advice, key, nonce):
    acknowledgement = json.dumps({'request': {'ack': {'key': key, 'nonce': nonce}}}, separators=(',', ':'))
    return {'hookSpecificOutput': {'hookEventName': 'PreToolUse',
            'additionalContext': 'Kritic focus advisory. ' + advice
                 + ' Acknowledge receipt with focus_critic ' + acknowledgement}}


def focus_before_tool(project, focus, payload):
    scope = digest(focus['scope'])
    tool_use = nonempty(payload.get('tool_use_id'))
    name = tool_basename(nonempty(payload.get('tool_name')))
    if name == 'focus_critic':
        content = payload.get('tool_input')
        request = content.get('request') if isinstance(content, dict) else None
        ack = request.get('ack') if isinstance(request, dict) else None
        if isinstance(ack, dict) and set(ack) == {'key','nonce'}:
            key, nonce = ack['key'], ack['nonce']
            if isinstance(key, str) and isinstance(nonce, str) and re.fullmatch(r'[0-9a-f]{64}', key) and re.fullmatch(r'[0-9a-f]{32}', nonce):
                with closing(sqlite3.connect(project['database'], timeout=0.25)) as db, db:
                    focus_tables(db)
                    db.execute('UPDATE focus_notices SET ack=? WHERE scope=? AND key=? AND nonce_sha=? AND ack IS NULL',
                               (tool_use, scope, key, hashlib.sha256(nonce.encode()).hexdigest()))
        return None
    turn = payload.get('turn_id')
    correction = read_focus_correction(focus, turn)
    if correction:
        key, source, text = correction
        with closing(sqlite3.connect(project['database'], timeout=0.25)) as db, db:
            focus_tables(db)
            db.execute('BEGIN IMMEDIATE')
            nonce = claim_focus_delivery(db, scope, key, turn, tool_use)
            if nonce:
                db.execute('INSERT INTO focus_corrections VALUES (?,?,?,?)',
                           (scope, key, source['path'], source['sha256']))
        # Do not forward earlier observer advice on a turn with a reviewed correction.
        return focus_context('Reviewed user correction:\n' + text, key, nonce) if nonce else None
    if not focus['notice'].is_file():
        return None
    notice = read_json(focus['notice'], 8192)
    if not isinstance(notice, dict) or notice.get('active') is not True:
        return None
    exact(notice, ('version','active','scope','key','observed_bytes','source_rows','signal'))
    key = notice['key']
    advice = FOCUS_ADVICE.get(notice['signal']) if isinstance(notice['signal'], str) else None
    if notice['version'] != 1 or notice['scope'] != focus['scope'] or not re.fullmatch(r'[0-9a-f]{64}', nonempty(key)):
        return None
    if advice is None:
        return None
    refs = notice['source_rows']
    if not isinstance(refs, list) or not 1 <= len(refs) <= 3:
        return None
    with closing(sqlite3.connect(project['database'], timeout=0.25)) as db, db:
        focus_tables(db)
        db.execute('BEGIN IMMEDIATE')
        current = db.execute('SELECT end_bytes FROM focus_events WHERE scope=? ORDER BY seq DESC LIMIT 1',(scope,)).fetchone()
        if not current or notice['observed_bytes'] != current[0] or focus['stream'].stat().st_size != current[0]:
            return None
        with focus['stream'].open('rb') as source:
            for item in refs:
                exact(item, ('id','offset','sha256'))
                if type(item['offset']) is not int or not 0 <= item['offset'] < current[0]:
                    return None
                source.seek(item['offset'])
                raw = source.readline(16_385)
                if not raw.endswith(b'\n') or len(raw) > 16_384 or hashlib.sha256(raw).hexdigest() != item['sha256']:
                    return None
        nonce = claim_focus_delivery(db, scope, key, turn, tool_use)
    return focus_context(advice, key, nonce) if nonce else None


def focus_delivery_status(project, session):
    enrolled = project.get('focus')
    if not isinstance(enrolled, dict) or enrolled.get('thread') != session:
        return []
    scope = {'project': enrolled['project'], 'actor': enrolled['actor'], 'thread': session,
             'task': project['task_id']}
    with closing(sqlite3.connect(project['database'], timeout=0.25)) as db:
        present = db.execute("SELECT 1 FROM sqlite_master WHERE type='table' AND name='focus_notices'").fetchone()
        if not present:
            return []
        scoped = digest(scope)
        receipts = {}
        if db.execute("SELECT 1 FROM sqlite_master WHERE type='table' AND name='focus_corrections'").fetchone():
            receipts = {key: {'correction_source': {'path': path, 'sha256': sha}}
                        for key, path, sha in db.execute(
                            'SELECT key,source_path,source_sha FROM focus_corrections WHERE scope=?', (scoped,))}
        return [{'key': key, 'turn_id': turn, 'tool_id': tool, 'ack_tool_id': ack, **receipts.get(key, {}),
                 'status': 'acknowledgement_observed' if ack is not None else 'attempted_forwarding'}
                for key, turn, tool, ack in db.execute(
                    'SELECT key,turn,tool,ack FROM focus_notices WHERE scope=? ORDER BY rowid DESC LIMIT 16',
                    (scoped,))]


def observe_focus_boundary(payload, project, evidence, identity, focus):
    """A native boundary observes a turn and makes no completion or delivery claim."""
    if identity is None or payload.get('stop_hook_active') is not False:
        return {}
    try:
        thread, actor = identity
        receipt = focus_receipt(project, evidence)
        boundary = {'thread': thread, 'actor': actor, 'turn_id': payload['turn_id'],
                    'receipt': receipt, 'delivery': 'boundary_observed_delivery_unverified'}
        if focus:
            focus_record(project, focus, 'boundary:' + payload['turn_id'],
                         {'kind': 'safe_boundary', 'receipt': receipt})
        return {'focus_boundary': boundary}
    except (ValueError, OSError, sqlite3.Error) as error:
        return {'focus_gap': str(error)[:240]}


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
            if project.get('focus'):
                result['focus_delivery'] = focus_delivery_status(project, args.session)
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
                native = focus_identity(payload)
                session = native[0] if native else nonempty(payload.get('thread_id') or payload.get('session_id'))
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
