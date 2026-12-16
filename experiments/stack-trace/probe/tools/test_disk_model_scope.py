"""Small controls for the P04 model-matching preflight. No Windows devices required."""
import unittest
from contextlib import redirect_stdout
from unittest.mock import patch
import json
from io import StringIO
from pathlib import Path
import sys
from xml.etree.ElementTree import fromstring

sys.path.insert(0, str(Path(__file__).resolve().parent))
import disk_model_scope as scope
from disk_model_scope import Hold, examine, private_target, read_snapshot


class ScopeTests(unittest.TestCase):
    def setUp(self):
        self.target = r"LAB\MODEL\TARGET"
        self.system = r"LAB\OTHER\OS"
        self.model = r"LAB\MODEL"
        self.roster = {self.target: ((r"LAB\UNIQUE", self.model), ()),
                       self.system: ((r"LAB\OTHER",), ())}
        self.snapshot = (self.roster, {self.target, self.system})

    def test_other_singleton_must_not_rescue_bound_collision(self):
        self.roster["DISCONNECTED"] = (("X",), (self.model,))
        self.assertEqual(examine(lambda: self.snapshot, lambda _: {self.target}, self.target)[3], 1)
        self.assertFalse(scope.examine_bound(lambda: self.snapshot, self.fail,
                                             self.target, self.model, self.system))

    def test_only_the_fixed_model_is_checked_twice(self):
        seen = []
        def native(value):
            seen.append(value)
            return {self.target}
        self.assertTrue(scope.examine_bound(lambda: self.snapshot, native,
                                            self.target, self.model, self.system))
        self.assertEqual(seen, [self.model, self.model])
        self.assertFalse(scope.examine_bound(lambda: self.snapshot,
                                             lambda _: {self.target, "OTHER_CLASS"},
                                             self.target, self.model, self.system))

    def test_bound_mismatch_and_changing_evidence_hold(self):
        for target, model, system in [(self.target, self.model, self.target),
                                      (self.target, self.model, "MISSING"),
                                      (self.target, r"LAB\OTHER", self.system),
                                      ("MISSING", self.model, self.system)]:
            with self.assertRaises(Hold):
                scope.examine_bound(lambda: self.snapshot, self.fail, target, model, system)
        for second in (set(), {self.target, "OTHER_CLASS"}):
            matches = iter([{self.target}, second])
            with self.assertRaises(Hold):
                scope.examine_bound(lambda: self.snapshot, lambda _: next(matches),
                                    self.target, self.model, self.system)
        snaps = iter([self.snapshot, (self.roster, {self.system})])
        with self.assertRaises(Hold):
            scope.examine_bound(lambda: next(snaps), lambda _: {self.target},
                                self.target, self.model, self.system)

    def test_bound_cli_checks_the_selected_id_without_printing_it(self):
        def response(instance, model):
            return (f'<Device InstanceId="{instance}"><HardwareIds><HardwareId>{model}</HardwareId>'
                    '</HardwareIds><CompatibleIds><CompatibleId>GENERIC</CompatibleId>'
                    '</CompatibleIds></Device>')
        target = response(self.target, self.model)
        system = response(self.system, r"LAB\OTHER")
        extra = response(r"TEST\MODEL\EXTRA", self.model)
        for match, code, reason in [(target, 0, "only_bound_target_observed"),
                                    (target + extra, 2, "additional_match"),
                                    (system, 2, "inconclusive")]:
            calls = []
            def query(*args):
                calls.append(args)
                if args[0] == "/deviceid":
                    self.assertEqual(args, ("/deviceid", self.model))
                    devices = match
                else:
                    self.assertIn(args, [("/class", "DiskDrive", "/deviceids"),
                                         ("/class", "DiskDrive", "/connected")])
                    devices = target + system
                return fromstring(f"<PnpUtil>{devices}</PnpUtil>")
            stream = StringIO("\n".join([self.target, self.model, self.system]))
            out = StringIO()
            with patch.object(scope, "system_query", return_value=query), \
                    patch.object(sys, "argv", ["tool", "--bound-stdin"]), \
                    patch.object(sys, "stdin", stream), redirect_stdout(out):
                self.assertEqual(scope.main(), code)
            self.assertEqual(calls.count(("/deviceid", self.model)), 1 if match == system else 2)
            report = json.loads(out.getvalue())
            self.assertEqual(report["result"], reason)
            self.assertFalse(report.get("registration_authorized"))
            self.assertFalse(report.get("os_role_verified"))
            self.assertNotIn("LAB", out.getvalue())

    def test_bound_input_rejects_ambiguous_ids(self):
        def request(model):
            return f"{self.target}\r\n{model}\r\n{self.system}\r\n"
        self.assertEqual(scope.private_binding(StringIO(request(self.model.lower()))),
                         (self.target, self.model, self.system))
        for text in (request(""), request("NOSEPARATOR"), request("LAB\\*"),
                     request("LAB\\A,B"), request("/query\\A"), request("LAB\\A\nB"),
                     request(self.model) + "\n", self.target + "\n", request("LAB\\"+"X"*200)):
            with self.subTest(text=text), self.assertRaises(Hold):
                scope.private_binding(StringIO(text))

    def test_hardware_can_collide_with_a_disconnected_disks_compatible_id(self):
        roster = {"T": (("LAB\\ONE",), ()), "OS": (("LAB\\OS",), ("LAB\\ONE",))}
        snap = (roster, {"T"})
        self.assertEqual(examine(lambda: snap, self.fail, "T"), (2, 1, 1, 0))

    def test_native_query_must_return_only_the_intended_instance(self):
        snap = ({"T": (("LAB\\MODEL",), ())}, {"T"})
        self.assertEqual(examine(lambda: snap, lambda _: {"T", "OTHER-CLASS"}, "T")[-1], 0)
        self.assertEqual(examine(lambda: snap, lambda _: {"T"}, "T")[-1], 1)
        with self.assertRaises(Hold):
            examine(lambda: snap, lambda _: set(), "T")
        with self.assertRaises(Hold):
            examine(lambda: snap, self.fail, "NOT-CONNECTED")

    def test_target_input_must_name_exactly_one_instance(self):
        self.assertEqual(private_target(StringIO("lab\\one\r\n")), "LAB\\ONE")
        for value in ("", "one\ntwo\n", "one\n\n"):
            with self.assertRaises(Hold):
                private_target(StringIO(value))

    def test_change_during_query_and_missing_properties_are_inconclusive(self):
        snap = ({"T": (("LAB\\T",), ())}, {"T"})
        samples = iter((snap, (snap[0], set())))
        with self.assertRaises(Hold):
            examine(lambda: next(samples), lambda _: {"T"}, "T")
        missing = fromstring('<PnpUtil><Device InstanceId="T"><HardwareIds>'
                             '<HardwareId>LAB\\T</HardwareId></HardwareIds></Device></PnpUtil>')
        with self.assertRaises(Hold):
            read_snapshot(lambda *_: missing)


if __name__ == "__main__":
    unittest.main()
