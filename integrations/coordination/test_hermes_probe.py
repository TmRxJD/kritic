"""Coordination capability discovery coexists with the native Code Mode funnel."""
import importlib.util
from pathlib import Path
import sys
import types
import unittest
from unittest.mock import patch


def load_adapter(name, path):
    spec = importlib.util.spec_from_file_location(name, path)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


HERE = Path(__file__).resolve().parent
coordination = load_adapter("coordination_probe_adapter", HERE / "hermes_plugin.py")
funnel = load_adapter("coordination_probe_funnel", HERE.parent / "code-mode" / "hermes_plugin.py")


class NativeContext:
    def __init__(self):
        self.programmatic = False
        self.hooks = [("pre_tool_call", lambda tool_name, args, **kw:
                       funnel.gate(tool_name, args, self.programmatic))]

    def register_hook(self, name, callback):
        self.hooks.append((name, callback))

    def directive(self, tool_name, args, **kwargs):
        for event, callback in self.hooks:
            if event == "pre_tool_call":
                result = callback(tool_name=tool_name, args=args, **kwargs)
                if result and result.get("action") == "block":
                    return result["action"], result["message"]
        return None, None


class HermesCapabilityProbeTests(unittest.TestCase):
    def test_canonical_discovery_probe_preserves_exact_sentinel_denial(self):
        context = NativeContext()
        calls = []
        def dispatcher(tool_name, args, **kwargs):
            calls.append((tool_name, args, kwargs))
            return context.directive(tool_name, args, **kwargs)
        plugins = types.ModuleType("hermes_cli.plugins")
        plugins.get_pre_tool_call_directive = dispatcher
        parent = types.ModuleType("hermes_cli")
        parent.plugins = plugins
        with patch.dict(sys.modules, {"hermes_cli": parent, "hermes_cli.plugins": plugins}):
            coordination.register(context)
        self.assertEqual(len(calls), 1)
        tool_name, args, kwargs = calls[0]
        marker = args["_kritic_coordination_probe"]
        self.assertEqual(tool_name, "list_tools")
        self.assertEqual(kwargs["session_id"], marker)
        self.assertEqual(funnel.gate(tool_name, args, False), None)
        # The existing probe must retain its exact block result, not the funnel's denial.
        probe = context.hooks[1][1]
        self.assertEqual(probe(tool_name=tool_name, args=args),
                         {"action": "block", "message": marker})
        self.assertIsNone(probe(tool_name="list_tools", args={"_kritic_coordination_probe": marker + "-other"}))
        self.assertIsNone(probe(tool_name="read_file", args=args))
        self.assertIs(context.hooks[2][1], coordination.before_tool)
        self.assertIs(context.hooks[3][1], coordination.session_end)
        self.assertEqual(funnel.gate("read_file", {"path": "secret.txt"}, False)["action"], "block")

    def test_funnel_does_not_override_inner_permission_sentinel(self):
        context = NativeContext()
        sentinel = "inner-permission-sentinel"
        context.register_hook("pre_tool_call", lambda tool_name, args, **kw:
                              {"action": "block", "message": sentinel} if tool_name == "read_file" else None)
        context.programmatic = True
        self.assertEqual(context.directive("read_file", {"path": "denied.txt"}), ("block", sentinel))

    def test_registration_rejects_dispatcher_that_drops_probe_denial(self):
        context = NativeContext()
        plugins = types.ModuleType("hermes_cli.plugins")
        plugins.get_pre_tool_call_directive = lambda *args, **kwargs: (None, None)
        parent = types.ModuleType("hermes_cli")
        parent.plugins = plugins
        with patch.dict(sys.modules, {"hermes_cli": parent, "hermes_cli.plugins": plugins}):
            with self.assertRaisesRegex(RuntimeError, "did not honor the coordination blocking probe"):
                coordination.register(context)
        self.assertFalse(any(callback is coordination.before_tool for _, callback in context.hooks))


if __name__ == "__main__":
    unittest.main()
