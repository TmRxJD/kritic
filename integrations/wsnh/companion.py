"""Standalone WSNH validation with an optional Kritic ledger integration."""
import hashlib
import json
from pathlib import Path
import sys

_here = Path(__file__).resolve().parent
sys.path.insert(0, str(_here))
import validator


def run(value):
    plugin = isinstance(value, dict) and 'args' in value
    request = value.get('args', {}).get('request') if plugin else value
    if not isinstance(request, dict):
        raise ValueError('WSNH requires a JSON request object')
    if request.get('action') in ('fresh_schema', 'fresh_prepare', 'fresh_execute', 'fresh_validate_receipt'):
        # Compile current provider bytes; do not consume stale import caches or pyc.
        import types
        provider_path = _here / 'fresh_execution.py'
        provider = types.ModuleType('wsnh_fresh_execution')
        provider.__file__ = str(provider_path)
        import marshal
        provider_bytes = provider_path.read_bytes()
        provider_code = compile(provider_bytes, str(provider_path), 'exec')
        provider.__wsnh_source_sha256__ = hashlib.sha256(provider_bytes).hexdigest()
        # Serialize the compiled object solely to hash it.
        # nosemgrep: python.lang.security.audit.marshal.marshal-usage
        provider.__wsnh_code_sha256__ = hashlib.sha256(marshal.dumps(provider_code)).hexdigest()
        # Provider source comes from the fixed installed companion directory.
        # nosemgrep: python.lang.security.audit.exec-detected.exec-detected
        exec(provider_code, provider.__dict__)  # nosec B102
        result = provider.run(request)
    elif request.get('action') == 'validate':
        validator.obj(request, ('action', 'plan'))
        plan = validator.validate(request['plan'], validator.read_pin, validator.relative_path)
        result = {'valid': True, 'contract_version': validator.CONTRACT_VERSION,
                  'plan_sha256': hashlib.sha256(json.dumps(plan, sort_keys=True).encode()).hexdigest(),
                  'admitted': False, 'coverage': 'Standalone structure and pinned evidence; no Kritic ledger or model required'}
    else:
        if request.get('phase') not in ('plan', 'status'):
            raise ValueError('Use action=validate for standalone WSNH, or task phase=plan/status for Kritic admission')
        coordinator = _here.parent if (_here.parent / 'tasks.py').is_file() else _here.parent / 'coordination'
        if not (coordinator / 'tasks.py').is_file():
            raise ValueError('Kritic ledger integration unavailable; standalone action=validate and --schema remain available')
        sys.path.insert(0, str(coordinator))
        from tasks import task
        result = task(request)
    if plugin:
        approved = request.get('action') != 'fresh_execute' or result['status'] == 'succeeded'
        return {'ok': approved, 'approval': approved, 'summary': 'WSNH evidence contract checked' if approved else 'Fresh execution did not succeed',
                'findings': [], 'metrics': {}, 'task': result}
    return result


def main():
    plugin = False
    try:
        if sys.argv[1:] == ['--schema']:
            print(json.dumps(validator.schema()))
            return 0
        if len(sys.argv) == 3 and sys.argv[1] in ('--request-json', '--validate-json'):
            raw = sys.argv[2].encode()
            validate_only = sys.argv[1] == '--validate-json'
        elif len(sys.argv) == 1:
            raw = sys.stdin.buffer.read(1_000_001)
            validate_only = False
        else:
            raise ValueError('Use --schema, --validate-json PLAN, --request-json REQUEST, or JSON stdin')
        if len(raw) > 1_000_000:
            raise ValueError('WSNH input exceeds 1 MB')
        value = json.loads(raw)
        if validate_only:
            value = {'action': 'validate', 'plan': value}
        plugin = isinstance(value, dict) and 'args' in value
        print(json.dumps(run(value)))
        return 0
    except Exception as error:
        result = {'error': str(error)}
        if plugin:
            result.update(ok=False, approval=False, summary='WSNH evidence contract failed',
                          findings=[{'severity': 'high', 'message': str(error)}], metrics={})
        print(json.dumps(result))
        return 1


if __name__ == '__main__':
    sys.exit(main())
