"""Two independent extension sightings. No guest, device or trace session."""
import json
from copy import deepcopy
from pathlib import Path
import sys
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parent))
from test_extend_evidence import window, snapshot
from extend_pair import compare, positive, read_stream, receipt


def fixture(deny):
    app, upper = window()
    # One QPC domain inside this arm only. Counts are not clocks.
    app['ticks'] = [t*10 for t in app['ticks']]
    for row in upper:
        row['tick'] *= 10
        if not deny:
            row['id'] = 6
    if not deny:
        upper[3].update(kind=3, status=0)
        app.update(success=True, error=0, after=snapshot(33, 67583))
    lower = deepcopy(upper)
    if deny:
        del lower[3]
    for n, row in enumerate(lower):
        row['id'], row['seq'] = 5, n+1
        row['tick'] += -3 if row['kind'] in (1, 2) else 3
    # FilterUnload of the lower instance starts only after the upper End.
    lower[-2]['tick'], lower[-1]['tick'] = 760, 770
    role='deny' if deny else 'pass'
    app.update(role=role,boot=13+deny,session=('a' if deny else 'b')*32,complete=True)
    return dict(role=role,app=app, rows=upper+lower, hz=10_000_000, boot=13+deny,
                session=('a' if deny else 'b')*32, before=['D01Veto', 'D01Witness'],
                after=['D01Veto', 'D01Witness'])


def trace(rows):
    return b'\n'.join(json.dumps(x).encode('ascii') for x in [
        dict(clock=1,frequency=10_000_000), *rows, dict(seal=1,seen=len(rows),buffers=42)])+b'\n'


class MatchedArms(unittest.TestCase):
    def test_control_first_and_no_lower_proof_by_default(self):
        p, d = fixture(False), fixture(True)
        self.assertTrue(positive(p)['ready_for_comparison'])
        outcome = compare(p, d)
        self.assertEqual(outcome['pass']['independent_lower_count'], 1)
        self.assertTrue(outcome['pass']['ntfs_grew'])
        self.assertEqual(outcome['deny']['independent_lower_count'], 0)
        self.assertTrue(outcome['deny']['api_denied'])
        self.assertTrue(outcome['deny']['same_ntfs_geometry'])
        self.assertIsNone(outcome['deny']['media_unchanged'])
        self.assertTrue(outcome['refusal_observed'])
        self.assertFalse(outcome['qualified'])

    def test_no_inference_from_partial_stream_or_mismatched_identity(self):
        for arm in (False, True):
            for index in range(len(fixture(arm)['rows'])):
                p,d=fixture(False),fixture(True)
                target=d if arm else p
                del target['rows'][index]
                self.assertIsNone(compare(p,d)['deny']['independent_lower_count'])
            for field,bad in [('pid',91),('tid',0),('seq',1),('lost',1),('minor',4),
                              ('tick',180),('code',0x7c0d0),('id',4),('declared',8)]:
                p,d=fixture(False),fixture(True)
                target=d if arm else p
                target['rows'][9][field]=bad
                self.assertIsNone(compare(p,d)['deny']['independent_lower_count'],field)
        for key in ('boot','session'):
            p,d=fixture(False),fixture(True)
            d[key]=p[key]
            self.assertIsNone(compare(p,d)['deny']['independent_lower_count'])
        for key in ('before','after'):
            p,d=fixture(False),fixture(True)
            d[key].reverse()
            self.assertIsNone(compare(p,d)['deny']['independent_lower_count'])
        p,d=fixture(False),fixture(True)
        d['rows'].append(d['rows'][-1])
        self.assertIsNone(compare(p,d)['deny']['independent_lower_count'])
        d=fixture(True)
        d['rows'][-2]['tick']=703
        self.assertIsNone(compare(p,d)['deny']['independent_lower_count'])

    def test_false_positive_does_not_arm_refusal(self):
        p=fixture(False)
        del p['rows'][10]
        for i, row in enumerate(p['rows'][7:],1):
            row['seq']=i
        self.assertIsNone(positive(p)['independent_lower_count'])
        self.assertFalse(positive(p)['ready_for_comparison'])
        for field in ('complete','role','boot','session'):
            p=fixture(False)
            del p['app'][field]
            self.assertFalse(positive(p)['ready_for_comparison'],field)
        p=fixture(False)
        p['app']['complete']=False
        self.assertFalse(positive(p)['ready_for_comparison'])
        p=fixture(False)
        del p['role']
        self.assertFalse(positive(p)['ready_for_comparison'])
        for values in (dict(after=snapshot(33,65535)),dict(after=snapshot(33,67583,42)),
                       dict(success=False),dict(calls=2),dict(error=5)):
            p,d=fixture(False),fixture(True)
            p['app'].update(values)
            self.assertFalse(positive(p)['ready_for_comparison'])
            self.assertIsNone(compare(p,d)['deny']['independent_lower_count'])
        p,d=fixture(False),fixture(True)
        p['rows'][10]['declared']=7
        self.assertFalse(positive(p)['ready_for_comparison'])
        p=fixture(False)
        p['rows'][10]['tick']=p['rows'][3]['tick']
        self.assertFalse(positive(p)['ready_for_comparison'])

    def test_lower_hit_after_local_refusal_is_a_contradiction(self):
        p,d=fixture(False),fixture(True)
        d['rows'][7:]=deepcopy(p['rows'][7:])
        out=compare(p,d)
        self.assertEqual(out['deny']['independent_lower_count'],1)
        self.assertFalse(out['refusal_observed'])
        for key,value in [('error',87),('after',snapshot(33,67583))]:
            d=fixture(True)
            d['app'][key]=value
            out=compare(p,d)
            self.assertEqual(out['deny']['independent_lower_count'],0)
            self.assertFalse(out['refusal_observed'])

    def test_receipt_binds_the_projection_and_the_loaded_pair(self):
        import base64
        import hashlib
        arm = fixture(False)
        app = dict(arm['app'])
        enc = lambda b: base64.b64encode(b).decode('ascii')
        for key in ('anchor', 'before', 'after'):
            app[key] = list(map(enc, app[key]))
        app['payload'] = enc(app['payload'])
        raw = json.dumps(app).encode()
        stream = trace(arm['rows'])
        context = dict(session=arm['session'], boot=arm['boot'], role='pass',
                       app_sha256=hashlib.sha256(raw).hexdigest(),
                       projection_sha256=hashlib.sha256(stream).hexdigest(),
                       before=[['D01Veto', '226487.931', 0], ['D01Witness', '226487.930', 0]])
        context['after'] = deepcopy(context['before'])
        self.assertTrue(positive(receipt(raw,stream,context))['ready_for_comparison'])
        for key, value in [('session','e'*32),('boot',7),('role','deny'),
                           ('app_sha256','0'*64),('projection_sha256','0'*64)]:
            with self.assertRaises(ValueError):
                receipt(raw,stream,dict(context,**{key:value}))
        for order in ([['D01Veto','226487.931',0],['Other','226487.9305',0],['D01Witness','226487.930',0]],
                      [['D01Veto','226487.931',0],['D01Witness','226487.930',1]],
                      list(reversed(context['after'])), context['after']*2):
            with self.assertRaises(ValueError):
                receipt(raw,stream,dict(context,before=order,after=order))

    def test_trace_projection_requires_its_footer_and_unique_keys(self):
        rows=fixture(True)['rows']
        blob=trace(rows)
        self.assertEqual(read_stream(blob),(10_000_000,rows))
        for bad in (b'',blob[:-30],blob+blob,blob.replace(b'"seen": 13',b'"seen": 11'),
                    blob.replace(b'"seq":',b'"seq": 1, "seq":',1),blob.replace(b'"buffers": 42',b'"buffers": 0')):
            with self.assertRaises(ValueError):
                read_stream(bad)


if __name__ == '__main__':
    unittest.main()
