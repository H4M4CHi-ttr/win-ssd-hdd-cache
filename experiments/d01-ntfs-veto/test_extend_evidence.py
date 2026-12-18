"""Synthetic SDK records, no system handles or volume access."""
from copy import deepcopy
from pathlib import Path
import struct
import sys
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parent))
from extend_evidence import extension_input, review_denial


def snapshot(capacity, sectors, identity=15):
    extent = struct.pack('<I4xI4xqq', 1, 1, 1 << 20, capacity << 20)
    ntfs = struct.pack('<Qqq16xII48x', identity, sectors, sectors//8, 512, 4096)
    return extent, ntfs


def window():
    initial = snapshot(32, 65535)
    before = snapshot(33, 65535)
    app = dict(anchor=initial, before=before, after=before,
               ticks=(8, 14, 15, 21, 24, 38, 42, 58, 62, 80),
               same_handle=True, pid=71, tid=51, calls=1,
               payload=struct.pack('<q', 67584), code=0x900f0, error=5,
               success=False, bytes=0, frequency=10_000_000)
    rows = []
    for kind, code, tick in [(1, 0, 5), (2, 0, 10), (3, 0x90064, 18),
                             (4, 0x900f0, 30), (3, 0x90064, 50), (5, 2, 70), (6, 0, 75)]:
        rows.append(dict(id=4, version=1, size=32, seq=len(rows)+1, tick=tick,
                         pid=71, tid=51, minor=0, kind=kind, code=code,
                         lost=0, status=0xc0000022 if kind==4 else 0,
                         declared=8 if kind==4 else 0))
    return app, rows


class TestExtension(unittest.TestCase):
    def test_require_free_space_in_the_partition_not_free_disk_space(self):
        app, _ = window()
        self.assertEqual(extension_input(app['anchor'], app['before']), struct.pack('<q', 67584))
        for bad in (snapshot(32, 65535), snapshot(33, 67583), snapshot(33, 65535, 16)):
            with self.assertRaises(ValueError):
                extension_input(app['anchor'], bad)
        for which, off in ((0, 0), (0, 8), (0, 16), (0, 24), (1, 16), (1, 40), (1, 44)):
            item = list(app['before'])
            row = bytearray(item[which])
            row[off] ^= 1
            item[which] = bytes(row)
            with self.assertRaises(ValueError):
                extension_input(app['anchor'], tuple(item))

    def test_one_local_observation_is_not_a_media_or_transfer_proof(self):
        a, events = window()
        result = review_denial(a, events, 10_000_000)
        self.assertEqual(result['local_denial_sequence'], 4)
        self.assertTrue(result['same_ntfs_geometry'] and result['api_denied'])
        self.assertIsNone(result['independent_lower_count'])
        self.assertIsNone(result['media_unchanged'])
        a['after'] = snapshot(33, 67583)
        a['error'] = 87
        different = review_denial(a, events, 10_000_000)
        self.assertFalse(different['same_ntfs_geometry'] or different['api_denied'])
        self.assertEqual(different['local_denial_sequence'], 4)

    def test_before_query_has_its_own_call_boundaries(self):
        original, events = window()
        self.assertEqual(review_denial(original, events, original['frequency'])['local_denial_sequence'], 4)
        for tick in (14, 15, 16, 20, 21, 22, 23):
            bad = deepcopy(events)
            bad[2]['tick'] = tick
            with self.assertRaises(ValueError):
                review_denial(original, bad, original['frequency'])
        legacy = dict(original, ticks=(8, 14, 24, 38, 42, 58, 62, 80))
        with self.assertRaises(ValueError):
            review_denial(legacy, events, original['frequency'])

    def test_identity_mismatch_boundary_loss_and_older_event_id(self):
        a, events = window()
        with self.assertRaises(ValueError):
            review_denial(a, events, 1000)
        for key, value in [('id',3), ('version',2), ('size',40), ('lost',1),
                           ('tick',23), ('tick',37), ('code',0x7c0d0), ('tid',100),
                           ('pid',100), ('kind',3), ('minor',4), ('seq',True),
                           ('declared',7), ('status',0)]:
            bad = deepcopy(events)
            bad[3][key] = value
            with self.assertRaises(ValueError, msg=key):
                review_denial(a, bad, a['frequency'])
        for key, value in [('calls',2),('same_handle',False),('after',snapshot(33,65535,14)),
                           ('payload',struct.pack('<q',2048)), ('code',0x7c0d0)]:
            with self.assertRaises(ValueError):
                review_denial(dict(a, **{key:value}), events, a['frequency'])
        for n in range(len(events)):
            with self.assertRaises(ValueError):
                review_denial(a, events[:n] + events[n+1:], a['frequency'])
        multi = deepcopy(events[:4] + [events[3]] + events[4:])
        multi[4] = dict(events[3], tick=31)
        for i, e in enumerate(multi, start=1):
            e['seq'] = i
        with self.assertRaises(ValueError):
            review_denial(a, multi, a['frequency'])


if __name__ == '__main__':
    unittest.main()
