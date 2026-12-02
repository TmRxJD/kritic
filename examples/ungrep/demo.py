"""Run the real CLI/MCP example in a NEW permanent destination; no model is used."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import queue
import shutil
import subprocess  # nosec B404
import sys
import threading
import time

if sys.version_info < (3, 11):
    raise SystemExit('This proof runner requires Python 3.11 or newer')


def require(condition, message):
    """Keep proof obligations active even when Python runs with -O."""
    if not condition:
        raise RuntimeError(message)

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument('--binary', required=True, type=Path)
parser.add_argument('--destination', required=True, type=Path)
parser.add_argument('--cargo-target-dir', type=Path,
                    help='Explicit operator-selected build directory; otherwise use Cargo configuration')
args = parser.parse_args()
binary = args.binary.resolve(strict=True)
destination = args.destination.resolve()
if destination.exists():
    raise SystemExit('Destination exists; preserve its evidence and choose a new directory')
source = Path(__file__).resolve().parent
if destination.is_relative_to(source):
    raise SystemExit('Choose a permanent destination outside the example source directory')
shutil.copytree(source, destination, ignore=lambda path, names: {
    name for name in names if name in ('target', 'Cargo.lock', 'demo.py', '__pycache__')
    or (Path(path).name == '.kritic' and name == 'ungrep')
})
evidence = destination / 'evidence'
evidence.mkdir()
env = dict(os.environ, KRITIC_HOME=str(destination/'runtime'),
           KRITIC_RUNS_DIR=str(evidence/'runs'), KRITIC_BACKEND='off',
           KRITIC_KEV_BACKEND='off', KRITIC_CAP_ARCHITECTURE='true')
hidden = getattr(subprocess, 'CREATE_NO_WINDOW', 0)
checks = []

def run(label, argv, parse=False):
    # Callers select local Cargo or the operator-supplied Kritic executable.
    completed = subprocess.run([str(arg) for arg in argv], cwd=destination,  # nosec B603
        env=env, capture_output=True, text=True, encoding='utf-8', timeout=180,
        creationflags=hidden, check=False)
    (evidence/f'{label}.stdout').write_text(completed.stdout, encoding='utf-8')
    (evidence/f'{label}.stderr').write_text(completed.stderr, encoding='utf-8')
    checks.append({'check':label, 'exit_code':completed.returncode})
    if completed.returncode:
        raise RuntimeError(f'{label} failed; inspect retained stderr; no retry')
    return json.loads(completed.stdout) if parse else None

cargo = shutil.which('cargo.exe') or shutil.which('cargo')
if not cargo:
    raise SystemExit('Cargo is required to prove the example tests still pass')
cargo_tests = [cargo,'test','--manifest-path',destination/'Cargo.toml','--offline']
if args.cargo_target_dir:
    cargo_tests.extend(['--target-dir', args.cargo_target_dir.resolve()])
run('baseline-tests', cargo_tests)
before = run('baseline-analysis', [binary,'ungrep','--base-dir',destination,'--full'], True)
require(before['advisory'] and before['approval_effect'] == 'none', 'Baseline must remain advisory')
require(any('InventoryService' in belief['owner'] for belief in before['beliefs']), 'Baseline ownership missing')
require(not any(f['kind'] == 'ownership_violation' for f in before['architectural_drift']), 'Unexpected baseline ownership violation')

stderr = (evidence/'mcp.stderr').open('w', encoding='utf-8')
# Python >=3.11 is enforced above; this compatibility rule targets pre-3.6 runtimes.
# The operator supplies the exact local Kritic executable.
# nosemgrep: python36-compatibility-Popen2
server = subprocess.Popen([str(binary),'serve'], cwd=destination, env=env,  # nosec B603
    stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=stderr, text=True,
    encoding='utf-8', creationflags=hidden)
messages = queue.Queue()
def receive():
    for line in server.stdout:
        messages.put(json.loads(line))
threading.Thread(target=receive, daemon=True).start()
wire = []
counter = 0
def rpc(method, params):
    global counter
    counter += 1
    request = {'jsonrpc':'2.0','id':counter,'method':method,'params':params}
    server.stdin.write(json.dumps(request)+'\n')
    server.stdin.flush()
    deadline = time.monotonic()+30
    while True:
        response = messages.get(timeout=max(0.01, deadline-time.monotonic()))
        if response.get('id') == counter:
            wire.append({'request':request,'response':response})
            if 'error' in response:
                raise RuntimeError(response['error'])
            return response['result']
def tool(name, arguments):
    result = rpc('tools/call', {'name':name,'arguments':arguments})
    if result.get('isError'):
        raise RuntimeError(result)
    value = result.get('structuredContent')
    if value is None:
        value = json.loads(next(item['text'] for item in result['content'] if item['type']=='text'))
    checks.append({'check':'mcp-'+name,'passed':True})
    return value

try:
    rpc('initialize', {'protocolVersion':'2024-11-05','capabilities':{},
        'clientInfo':{'name':'ungrep-example-proof','version':'1'}})
    server.stdin.write(json.dumps({'jsonrpc':'2.0','method':'notifications/initialized'})+'\n')
    server.stdin.flush()
    names = {tool['name'] for tool in rpc('tools/list', {})['tools']}
    require({'architecture_critic','compartment_activate','continuity_critic','architecture_trace'} <= names, 'MCP tools missing')
    activated = tool('compartment_activate', {'base_dir':str(destination),
        'compartments':['inventory'],'max_bytes':6000})
    require(activated['beliefs'] and len(json.dumps(activated,separators=(',',':')).encode()) <= 6000, 'Activation missing beliefs or exceeds budget')
    doc = destination/'README.md'
    continuity = tool('continuity_critic', {'base_dir':str(destination),
        'path':'README.md','line':9,'before':0,'after':100,
        'expected_sha256':hashlib.sha256(doc.read_bytes()).hexdigest(),
        'proposal':'## Another option'})
    require(continuity['findings'] and continuity['approval_effect']=='none', 'Continuity mismatch not detected advisorially')
    trace = tool('architecture_trace', {'base_dir':str(destination),
        'symbol':'crate::inventory_service::InventoryService::add',
        'compartments':['inventory','persistence','combat'],
        'max_depth':2,'max_nodes':32,'max_edges':64})
    require(trace['routes'] and trace['graph_summary']['nodes'] <= 32, 'Trace missing routes or exceeds node budget')
    require(len(json.dumps(trace,separators=(',',':')).encode()) <= 8000, 'Trace response exceeds byte budget')
    full_trace=json.loads(Path(trace['evidence_path']).read_text(encoding='utf-8'))
    require(len(full_trace['graph']['nodes']) <= 32 and len(full_trace['graph']['edges']) <= 64, 'Retained graph exceeds budget')
    require(full_trace['observed_relations'], 'Retained trace lacks observed relations')
    shutil.copyfile(destination/'changes/inventory_ui.rs', destination/'src/inventory_ui.rs')
    run('candidate-tests', cargo_tests)
    after = tool('architecture_critic', {'base_dir':str(destination)})
    kinds = {finding['kind'] for finding in after['architectural_drift']}
    require({'ownership_violation','responsibility_leak','layer_boundary_violation'} <= kinds, 'Expected candidate violations missing')
    require(after['advisory'] and after['approval_effect']=='none', 'Candidate findings changed approval policy')
    full = json.loads(Path(after['full_result']).read_text(encoding='utf-8'))
    require(full['repository_mind']['contradiction_history'], 'Contradiction history missing')
    proof = {'passed':True,'binary_sha256':hashlib.sha256(binary.read_bytes()).hexdigest(),
        'baseline_snapshot':before['snapshot'],'candidate_snapshot':after['snapshot'],
        'both_example_test_runs_passed':True,'new_finding_kinds':sorted(kinds),
        'models_explicitly_disabled':True,'checks':checks,'evidence':str(evidence),
        'limits':'Rust/Markdown fixture proof; not a general accuracy or production-token-savings benchmark'}
    (evidence/'proof.json').write_text(json.dumps(proof,indent=2),encoding='utf-8')
    print(json.dumps(proof))
finally:
    (evidence/'mcp-wire.json').write_text(json.dumps(wire,indent=2),encoding='utf-8')
    server.stdin.close()
    try:
        server.wait(timeout=10)
    except subprocess.TimeoutExpired:
        server.kill()
        server.wait(timeout=10)
    stderr.close()
