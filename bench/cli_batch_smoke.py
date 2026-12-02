"""Real MCP command/evidence replay; no model calls or billing estimates.

Run with --exe /absolute/kritic --out /permanent/evidence/directory.
"""
import argparse
import json
import os
from pathlib import Path
import queue
import subprocess  # nosec B404
import sys
import threading
import time


def require(condition, message):
    if not condition:
        raise AssertionError(message)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--exe', required=True, type=Path)
    parser.add_argument('--out', required=True, type=Path)
    args = parser.parse_args()
    exe = args.exe.resolve(strict=True)
    root = args.out.resolve() / ('cli-batch-' + str(time.time_ns()))
    root.mkdir(parents=True)
    env = dict(os.environ, KRITIC_BACKEND='off', KRITIC_REVIEW_FOLLOW_UP='off', KRITIC_HOME=str(root/'home'), KRITIC_RUNS_DIR=str(root/'runs'))
    incoming = queue.Queue()
    log = (root/'server-stderr.log').open('w', encoding='utf8')
    # Explicit candidate executable, no shell; the process belongs only to this smoke.
    # Local developer-selected candidate, not remote input; argv is never passed to a shell.
    # Requires Python 3.11+, as used by project CI; this is not a Python 3.5 compatibility target.
    # nosemgrep: python.lang.security.audit.dangerous-subprocess-use-tainted-env-args.dangerous-subprocess-use-tainted-env-args, python.lang.compatibility.python36.python36-compatibility-Popen2
    child = subprocess.Popen([str(exe)], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=log,
                             text=True, encoding='utf8', env=env, creationflags=getattr(subprocess,'CREATE_NO_WINDOW',0))  # nosec B603
    def receive():
        try:
            for line in child.stdout:
                incoming.put(json.loads(line))
        except Exception as error:
            incoming.put({'reader_error':str(error)})
    threading.Thread(target=receive, daemon=True).start()
    request_id = 0
    wire = []
    def call(method, params):
        nonlocal request_id
        request_id += 1
        message = {'jsonrpc':'2.0','id':request_id,'method':method,'params':params}
        child.stdin.write(json.dumps(message)+'\n'); child.stdin.flush()
        deadline = time.monotonic()+60
        while time.monotonic()<deadline:
            result = incoming.get(timeout=max(.01,deadline-time.monotonic()))
            if result.get('id') != request_id:
                continue
            wire.append({'request':message,'response':result})
            if 'error' in result:
                raise RuntimeError(result['error'])
            return result['result']
        raise TimeoutError('candidate MCP response timed out')
    def tool(arguments):
        result = call('tools/call', {'name':'cli_run','arguments':arguments})
        if result.get('isError'):
            raise RuntimeError(result)
        return result.get('structuredContent') or json.loads(next(x['text'] for x in result['content'] if x['type']=='text'))
    try:
        call('initialize',{'protocolVersion':'2025-06-18','capabilities':{},'clientInfo':{'name':'cli-batch-smoke','version':'1'}})
        child.stdin.write(json.dumps({'jsonrpc':'2.0','method':'notifications/initialized'})+'\n'); child.stdin.flush()
        direct = []
        def command(index, mode):
            counter = root / (mode+'-'+str(index)+'.count')
            code = ('import json,sys;from pathlib import Path;'
                    f'p=Path({str(counter)!r});p.write_text(p.read_text()+"x" if p.exists() else "x");'
                    f'print(json.dumps({{"answer":{index},"noise":"z"*12000}}));'
                    + ("print('exact fixture failure',file=sys.stderr);sys.exit(7)" if index==2 else 'sys.exit(0)'))
            return {'id':'case'+str(index),'program':sys.executable,'args':['-c',code]}
        for i in range(3):
            command_value=command(i,'direct'); command_value.pop('id')
            direct.append(tool(dict(command_value,max_output_chars=20000)))
        schema=tool({'batch':{'schema':True}})
        if schema['input_schema']['additionalProperties'] is not False:
            raise AssertionError('deferred schema not strict')
        commands=[]
        for i in range(3):
            entry=command(i,'batch');entry['output']={'json_pointer':'/answer'};commands.append(entry)
        batch=tool({'batch':{'commands':commands,'concurrency':2,'max_output_chars':400}})
        normalized=[]
        for i,(before,after) in enumerate(zip(direct,batch['commands'],strict=True)):
            require(json.loads(before['stdout'])['answer']==json.loads(after['stdout'])==i, 'selected evidence changed')
            require(before['exit_code']==after['exit_code']==(7 if i==2 else 0), 'exit status changed')
            require(after['status']==('failed' if i==2 else 'succeeded'), 'batch failure classification changed')
            require((root/f'direct-{i}.count').read_text()=='x', 'direct command was retried')
            require((root/f'batch-{i}.count').read_text()=='x', 'batch command was retried')
            require(after['capture_complete'], 'output capture incomplete')
            stream=Path(after['evidence_dir'])/'stdout.txt'
            require(len(json.loads(stream.read_text())['noise'])==12000, 'raw evidence was destroyed')
            normalized.append({'answer':i,'exit_code':after['exit_code']})
        require('exact fixture failure' in batch['commands'][2]['stderr'], 'failure evidence omitted')
        require(batch['success'] is False and batch['complete'] is True, 'failed command reported successful')
        require(batch['returned_output_chars']<=400, 'aggregate output budget exceeded')
        before_chars=sum(len(json.dumps(value,ensure_ascii=False)) for value in direct)
        after_chars=len(json.dumps(batch,ensure_ascii=False))
        result={'required_evidence_equal':True,'commands_executed_per_mode':3,'no_retries':True,'failure_preserved':True,
                'direct_execution_calls':3,'batch_execution_calls':1,'one_time_deferred_schema_calls':1,
                'direct_result_chars':before_chars,'batch_result_chars':after_chars,
                'result_character_reduction_percent':round((1-after_chars/before_chars)*100,2),
                'normalized_evidence':normalized,'model_calls':0,'billing_savings':'not measured',
                'limits':'Synthetic three-command MCP replay; does not prove production adoption, model-turn or quota savings.'}
        (root/'wire.json').write_text(json.dumps(wire,indent=2),encoding='utf8')
        (root/'result.json').write_text(json.dumps(result,indent=2),encoding='utf8')
        print(json.dumps(dict(result,evidence=str(root/'result.json')),indent=2))
    finally:
        child.stdin.close()
        try:
            child.wait(timeout=10)
        except subprocess.TimeoutExpired:
            child.kill(); child.wait(timeout=10)
        log.close()


if __name__=='__main__':
    main()
