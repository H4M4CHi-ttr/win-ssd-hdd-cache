"""Small controls for the P04 model-matching preflight. No Windows devices required."""
import unittest
from io import StringIO
from xml.etree.ElementTree import fromstring

from disk_model_scope import Hold, examine, private_target, read_snapshot


class ScopeTests(unittest.TestCase):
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
