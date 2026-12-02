"""Deterministic WSNH contract shared by task gate and companion; no model or shell."""
import re

TIERS = ('internal', 'library', 'fork', 'port', 'adaptation', 'new')
CONTRACT_VERSION = 1
PROVIDERS = ('deterministic', 'cli_run.task', 'ungrep', 'acs', 'continuity')


def obj(value, required, optional=()):
    if not isinstance(value, dict) or set(value) - set(required) - set(optional) or set(required) - set(value):
        raise ValueError('WSNH object requires exactly: ' + ', '.join(required))


def prose(value):
    if (not isinstance(value, str) or not 8 <= len(value.strip()) <= 2000
            or re.fullmatch(r'(?i)(todo|tbd|none|n/a|unknown|placeholder|replace.*)', value.strip())
            or any(ord(c) < 32 for c in value)):
        raise ValueError('WSNH requires concise concrete text, not placeholders')


def seq(value, minimum=1, maximum=64):
    if not isinstance(value, list) or not minimum <= len(value) <= maximum:
        raise ValueError('WSNH requires a bounded evidence list')


def schema():
    text = {'type': 'string', 'minLength': 8, 'maxLength': 2000}
    identifier = {'type': 'string', 'minLength': 1, 'maxLength': 64}
    def array(items, low=1, high=64):
        return {'type': 'array', 'items': items, 'minItems': low, 'maxItems': high}
    def record(properties):
        return {'type': 'object', 'properties': properties, 'required': list(properties), 'additionalProperties': False}
    refs = array(identifier)
    pin = record({'path': {'type': 'string', 'minLength': 1, 'maxLength': 4096},
                  'sha256': {'type': 'string', 'pattern': '^[0-9a-f]{64}$'}})
    result = record({
        'version': {'const': 1},
        'outcome': text, 'constraints': array(text),
        'uncertainties': array(record({'question': text, 'status': {'enum': ['open', 'resolved']}, 'evidence': refs}), 0, 16),
        'blocked': {'type': 'boolean'},
        'pins': {'type': 'object', 'minProperties': 2, 'maxProperties': 64,
                 'propertyNames': {'pattern': '^[a-zA-Z0-9_.-]{1,64}$'}, 'additionalProperties': pin},
        'authority': record({'user_request': identifier, 'wsnh_skill': identifier}),
        'external_dependencies': array(identifier, 0),
        'reuse': array(record({'tier': {'enum': list(TIERS)}, 'decision': {'enum': ['selected', 'rejected']},
                              'reason': text, 'evidence': refs}), 1, 6),
        'providers': array(record({'provider': {'enum': list(PROVIDERS)}, 'capability': text,
                                  'disposition': {'enum': ['used', 'unavailable', 'not_applicable']},
                                  'reason': text, 'evidence': refs}), 1, 5),
        'impact': array(record({'path': {'type': 'string', 'minLength': 1, 'maxLength': 2000},
                               'behavior': text, 'checks': refs})),
        'checks': array(record({'id': identifier, 'command': text, 'evidence': refs})),
        'commit_plan': array(text, 1, 16),
        'framings': array(record({'kind': {'enum': ['outcome', 'contract', 'alternative']},
                                 'text': text, 'evidence': refs}), 0, 3),
        'graph': array(record({'source': text, 'target': text, 'relation': text,
                              'evidence': refs, 'unresolved': {'type': 'boolean'}}), 0)
    })
    result['properties']['authority']['properties']['researcher'] = identifier
    result['properties']['research'] = record({'disposition': {'enum': ['applied', 'not_applicable']},
                                               'reason': text, 'evidence': refs})
    provider = result['properties']['providers']['items']
    provider['properties'].update(research_evidence=refs, coverage=text)
    research = result['properties']['research']
    research['properties'].update(question=text, corpus=refs, source_route=text, decisive_evidence=refs,
                                  reuse=text, freshness=text, uncertainty_questions=array(text, 0, 16))
    return result


def validate(plan, read_pin, relative_path):
    """Validate bounded structure and current pinned bytes; not semantic truth."""
    obj(plan, tuple(schema()['required']), ('research',))
    if type(plan['version']) is not int or plan['version'] != 1 or type(plan['blocked']) is not bool:
        raise ValueError('WSNH version=1 and boolean blocked required')
    prose(plan['outcome'])
    seq(plan['constraints'])
    for value in plan['constraints']:
        prose(value)
    pins = plan['pins']
    if not isinstance(pins, dict) or not 2 <= len(pins) <= 64:
        raise ValueError('WSNH requires bounded source/report pins')
    for name, pin in pins.items():
        if not isinstance(name, str) or not re.fullmatch(r'[a-zA-Z0-9_.-]{1,64}', name):
            raise ValueError('WSNH invalid evidence identifier')
        read_pin(pin)

    def refs(values, minimum=1):
        seq(values, minimum)
        if any(not isinstance(x, str) or x not in pins for x in values) or len(set(values)) != len(values):
            raise ValueError('WSNH references must identify unique pinned evidence')

    obj(plan['authority'], ('user_request', 'wsnh_skill'), ('researcher',))
    for name in plan['authority'].values():
        refs([name])
    refs(plan['external_dependencies'], 0)
    if 'research' in plan:
        obj(plan['research'], ('disposition', 'reason', 'evidence'),
            ('question', 'corpus', 'source_route', 'decisive_evidence', 'reuse', 'freshness', 'uncertainty_questions'))
        if plan['research']['disposition'] not in ('applied', 'not_applicable'):
            raise ValueError('WSNH research disposition must be applied or not_applicable')
        prose(plan['research']['reason'])
        refs(plan['research']['evidence'])
        if plan['research']['disposition'] == 'applied':
            research = plan['research']
            obj(research, ('disposition', 'reason', 'evidence', 'question', 'corpus', 'source_route',
                           'decisive_evidence', 'reuse', 'freshness', 'uncertainty_questions'))
            for name in ('question', 'source_route', 'reuse', 'freshness'):
                prose(research[name])
            refs(research['corpus'])
            refs(research['decisive_evidence'])
            seq(research['uncertainty_questions'], 0, 16)
            if any(x not in {u['question'] for u in plan['uncertainties']} for x in research['uncertainty_questions']):
                raise ValueError('WSNH research uncertainty linkage must match declared questions')
    seq(plan['uncertainties'], 0, 16)
    for item in plan['uncertainties']:
        obj(item, ('question', 'status', 'evidence'))
        prose(item['question'])
        if item['status'] not in ('open', 'resolved'):
            raise ValueError('WSNH uncertainty status must be open or resolved')
        refs(item['evidence'])
    seq(plan['reuse'], 1, 6)
    last = -1
    for index, item in enumerate(plan['reuse']):
        obj(item, ('tier', 'decision', 'reason', 'evidence'))
        if item['tier'] not in TIERS or TIERS.index(item['tier']) <= last:
            raise ValueError('WSNH reuse search must follow internal/library/fork/port/adaptation/new order')
        if TIERS.index(item['tier']) != index:
            raise ValueError('WSNH reuse search must document each passed-over tier')
        last = TIERS.index(item['tier'])
        if item['decision'] != ('selected' if index == len(plan['reuse']) - 1 else 'rejected'):
            raise ValueError('WSNH reuse search stops at first satisfactory option')
        prose(item['reason'])
        refs(item['evidence'])
    seq(plan['providers'], 1, 5)
    seen = set()
    for item in plan['providers']:
        obj(item, ('provider', 'capability', 'disposition', 'reason', 'evidence'), ('research_evidence', 'coverage'))
        if item['provider'] not in PROVIDERS or item['provider'] in seen or item['disposition'] not in ('used', 'unavailable', 'not_applicable'):
            raise ValueError('WSNH invalid or duplicate evidence provider')
        if 'research_evidence' in item:
            refs(item['research_evidence'])
        if 'coverage' in item:
            prose(item['coverage'])
        seen.add(item['provider'])
        prose(item['capability'])
        prose(item['reason'])
        refs(item['evidence'])
    if not any(x['disposition'] == 'used' for x in plan['providers']):
        raise ValueError('WSNH requires an actual selected evidence provider')
    seq(plan['checks'])
    checks = {}
    for item in plan['checks']:
        obj(item, ('id', 'command', 'evidence'))
        if not isinstance(item['id'], str) or not item['id'] or item['id'] in checks:
            raise ValueError('WSNH check identifiers must be unique')
        prose(item['command'])
        refs(item['evidence'])
        checks[item['id']] = item['command']
    seq(plan['impact'])
    paths = set()
    for item in plan['impact']:
        obj(item, ('path', 'behavior', 'checks'))
        path = item['path']
        if relative_path(path) != path or path.endswith('/') or path in paths:
            raise ValueError('WSNH impact requires unique exact normalized files')
        paths.add(path)
        prose(item['behavior'])
        seq(item['checks'])
        if any(not isinstance(x, str) or x not in checks for x in item['checks']):
            raise ValueError('WSNH impact must map to selected checks')
    seq(plan['commit_plan'], 1, 16)
    for value in plan['commit_plan']:
        prose(value)
    complex_task = len(paths) > 1 or plan['blocked'] or any(x['status'] == 'open' for x in plan['uncertainties'])
    seq(plan['framings'], 3 if complex_task else 0, 3 if complex_task else 0)
    seq(plan['graph'], 1 if complex_task else 0, 64 if complex_task else 0)
    for item, kind in zip(plan['framings'], ('outcome', 'contract', 'alternative')):
        obj(item, ('kind', 'text', 'evidence'))
        if item['kind'] != kind:
            raise ValueError('WSNH requires outcome, contract, alternative framings')
        prose(item['text'])
        refs(item['evidence'])
    if len({x['text'].casefold().strip() for x in plan['framings']}) != len(plan['framings']):
        raise ValueError('WSNH framings must be distinct')
    for edge in plan['graph']:
        obj(edge, ('source', 'target', 'relation', 'evidence', 'unresolved'))
        for name in ('source', 'target', 'relation'):
            prose(edge[name])
        refs(edge['evidence'])
        if type(edge['unresolved']) is not bool:
            raise ValueError('WSNH graph unresolved must be boolean')
    return plan

def read_pin(reference):
    import hashlib
    from pathlib import Path
    obj(reference, ('path', 'sha256'))
    import ntpath
    raw_path = reference['path']
    if not isinstance(raw_path, str) or len(raw_path) > 4096 or raw_path.startswith(('\\\\', '//')) or ':' in ntpath.splitdrive(raw_path)[1]:
        raise ValueError('WSNH pins require local paths without devices or alternate streams')
    path = Path(raw_path)
    if not path.is_absolute() or not path.is_file() or path.stat().st_size > 1000000:
        raise ValueError('WSNH pin requires a bounded absolute local file')
    raw = path.read_bytes()
    if len(raw) > 1000000 or hashlib.sha256(raw).hexdigest() != reference['sha256']:
        raise ValueError('WSNH pinned evidence missing or stale')
    return raw


def relative_path(value):
    if not isinstance(value, str) or not value or len(value) > 2000 or '\\' in value or ':' in value:
        raise ValueError('WSNH impact must use normalized repository-relative paths')
    parts = value.split('/')
    if value.startswith('/') or any(p in ('', '.', '..') for p in parts) or any(ord(c) < 32 for c in value):
        raise ValueError('WSNH invalid relative path')
    return value
