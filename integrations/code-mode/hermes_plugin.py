"""Opt-in native Hermes Code Mode funnel, preserving inner dispatch hooks."""
import json
from pathlib import Path

CONTROL = frozenset(('clarify', 'ask_user', 'tool_search', 'list_tools'))
COORDINATION = frozenset(('mcp__kev_tools__worktree_evaluate', 'mcp_kev_tools_worktree_evaluate', 'mcp__kev-tools__worktree_evaluate'))
BOOTSTRAP_ACTIONS = frozenset(('schema','status','declare','release','recover','transfer'))


def name(tool):
    if not isinstance(tool,dict): return None
    function=tool.get('function')
    return function.get('name') if isinstance(function,dict) else tool.get('name')


def filter_request(request):
    if not isinstance(request,dict): raise ValueError('Native Code Mode requires an object request')
    tools=request.get('tools')
    if tools is None: return request
    if not isinstance(tools,list): raise ValueError('Native Code Mode requires a tool array')
    selected=[tool for tool in tools if name(tool) in CONTROL | COORDINATION | {'execute_code'}]
    updated=dict(request,tools=selected)
    if not any(name(tool)=='execute_code' for tool in selected):
        # Never silently fall back to exposing all data-plane tools.
        updated['tools']=[]
        updated.pop('tool_choice',None)
    elif updated.get('tool_choice') not in (None,'auto','none','required'):
        updated['tool_choice']='auto'
    return updated


def gate(tool_name, args, programmatic):
    if tool_name=='execute_code' or tool_name in CONTROL: return None
    if tool_name in COORDINATION and (args or {}).get('action') in BOOTSTRAP_ACTIONS: return None
    if programmatic: return None
    return {'action':'block','message':'Kritic Code Mode funnel: call this tool from execute_code through hermes_tools, batch independent calls and loop dependent processing in the cell, then print a compact decision packet. Direct data-plane calls are disabled. Permissions, ownership and update checks still apply to every inner call.'}


def register(ctx):
    settings=json.loads((Path(__file__).parent/'policy.json').read_text(encoding='utf8'))
    if set(settings)!={'enabled'} or not isinstance(settings['enabled'],bool): raise ValueError('Code Mode policy requires only enabled:boolean')
    if not settings['enabled']: return
    # This runtime marker is set by BOTH native local-kernel and remote-RPC
    # dispatch. It is not an agent-supplied flag in tool arguments.
    from tools.file_tools_read_tracking import is_programmatic_read
    if not callable(is_programmatic_read): raise RuntimeError('Native Code Mode dispatch marker unavailable')
    def request(request,**kwargs):
        return {'request':filter_request(request),'source':'kritic-code-mode','reason':'Route data-plane calls through native execute_code'}
    def before(tool_name='',args=None,**kwargs):
        return gate(tool_name,args,is_programmatic_read())
    ctx.register_middleware('llm_request',request)
    ctx.register_hook('pre_tool_call',before)
