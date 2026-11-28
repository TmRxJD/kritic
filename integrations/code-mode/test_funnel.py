"""Portable contract tests; actual Hermes dispatcher/kernel is tested separately."""
import importlib.util
from pathlib import Path
import unittest

spec=importlib.util.spec_from_file_location('funnel',Path(__file__).parent/'hermes_plugin.py')
funnel=importlib.util.module_from_spec(spec);spec.loader.exec_module(funnel)


class FunnelTests(unittest.TestCase):
    def test_direct_calls_denied_inner_calls_allowed_and_argument_cannot_spoof_origin(self):
        self.assertEqual(funnel.gate('read_file',{'programmatic':True},False)['action'],'block')
        self.assertIsNone(funnel.gate('read_file',{},True))
        self.assertIsNone(funnel.gate('execute_code',{},False))
        self.assertIsNone(funnel.gate('tool_search',{},False))
        self.assertIsNone(funnel.gate('mcp__kev_tools__worktree_evaluate',{'action':'recover'},False))
        self.assertEqual(funnel.gate('mcp__kev_tools__worktree_evaluate',{'action':'evaluate'},False)['action'],'block')

    def test_filters_only_frontier_schemas_preserving_request_and_control(self):
        request={'model':'unchanged','tools':[{'type':'function','function':{'name':n}} for n in ('execute_code','read_file','terminal','tool_search')],'messages':[{'role':'user','content':'original'}]}
        result=funnel.filter_request(request)
        self.assertEqual([funnel.name(t) for t in result['tools']],['execute_code','tool_search'])
        self.assertEqual(len(request['tools']),4)
        self.assertIs(result['messages'],request['messages'])
        self.assertEqual(result['model'],'unchanged')

    def test_missing_executor_does_not_reexpose_data_tools(self):
        result=funnel.filter_request({'tools':[{'name':'read_file'}],'tool_choice':{'name':'read_file'}})
        self.assertEqual(result['tools'],[])
        self.assertNotIn('tool_choice',result)


if __name__=='__main__': unittest.main()
