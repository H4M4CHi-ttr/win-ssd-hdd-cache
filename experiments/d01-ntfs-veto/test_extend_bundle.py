"""Synthetic refusal controls and the interpreter are separate from laboratory admission."""
from pathlib import Path
import hashlib
import json
import subprocess
import sys
import tempfile
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parent))
from test_extend_pair import fixture,trace
from test_extend_media import sample


def bundle(root, deny):
    import base64
    arm=fixture(deny)
    a=arm['app']
    enc=lambda b:base64.b64encode(b).decode('ascii')
    for k in ('anchor','before','after'):
        a[k]=list(map(enc,a[k]))
    a['payload']=enc(a['payload'])
    root.mkdir()
    items={'app.json':json.dumps(a).encode(),'controls.jsonl':trace(arm['rows'])}
    order=[['D01Veto','226487.931',0],['D01Witness','226487.930',0]]
    info=dict(boot=a['boot'],session=a['session'],role=a['role'],before=order,after=order)
    for name,data in items.items():
        (root/name).write_bytes(data)
        k='app' if name=='app.json' else 'projection'
        info[k+'_sha256']=hashlib.sha256(data).hexdigest()
    if deny:
        data=json.dumps(sample(arm)).encode()
        (root/'media.json').write_bytes(data)
        info['media_sha256']=hashlib.sha256(data).hexdigest()
    (root/'binding.json').write_text(json.dumps(info),encoding='utf8')


class TestBundle(unittest.TestCase):
    def test_cli_never_grants_authority_or_drops_a_bad_control(self):
        def inspect(*args):
            cmd=[sys.executable,'-I','-B',str(Path(__file__).with_name('check_extend_pair.py'))]
            r=subprocess.run([*cmd,*map(str,args)],capture_output=True,timeout=8)
            self.assertFalse(r.stderr)
            out=json.loads(r.stdout)
            self.assertFalse(out['qualified'])
            self.assertNotIn('session',str(out))
            return r.returncode,out
        with tempfile.TemporaryDirectory()as td:
            root=Path(td)
            p,d=root/'first',root/'second'
            bundle(p,False)
            code,one=inspect('--control',p)
            self.assertEqual(code,4)
            self.assertTrue(one['pass']['ready_for_comparison'])
            bundle(d,True)
            code,pair=inspect('--compare',p,d)
            self.assertEqual(code,4)
            self.assertTrue(pair['refusal_observed'])
            self.assertTrue(pair['deny']['media_unchanged'])
            self.assertEqual(inspect('--compare',d,p)[0],2)
            (d/'media.json').write_bytes(b'{}')
            rc,held=inspect('--compare',p,d)
            self.assertEqual(rc,2)
            self.assertTrue(held['refusal_observed'])
            self.assertIsNone(held['deny']['media_unchanged'])
            (p/'controls.jsonl').write_bytes(b'')
            self.assertEqual(inspect('--compare',p,d)[0],2)
            self.assertEqual(inspect('--control',p)[0],2)


if __name__ == '__main__':
    unittest.main()
