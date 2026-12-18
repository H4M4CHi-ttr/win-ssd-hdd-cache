"""Only synthetic SDK records and caller receipts, never Windows calls."""
from hashlib import sha256
import json
from pathlib import Path
import sys
import unittest

sys.path.insert(0,str(Path(__file__).resolve().parent))
from unload_lifetime import diagnose, inspect_lifetime

U,L = 'D01Veto','D01Witness'
SESSION = 'a'*32


def fixture():
    data = {}
    rows = []
    for name,role,bound,start in [(U,6,21,40),(L,5,20,60)]:
        intent = dict(Session=SESSION,Name=name,Boot=100,Frequency=1000,
                      Intent=start-2,Caller='fltlib!FilterUnload')
        data[name+'.intent.json'] = intent
        data[name+'.result.json'] = dict(intent,Begin=start,Return=start+9,HRESULT='0x00000000',
            Token=dict(Pid=100,Tid=2,Sample=start-1,State='enabled',Source='thread',Error=0))
        for seq,(kind,tick) in enumerate(zip((1,2,7,8,5,9,6),
                (role,bound,start+1,start+2,start+3,start+4,start+5),strict=True),1):
            rows.append(dict(id=role,version=2,size=32,seq=seq,kind=kind,code=2 if kind==5 else 0,
                          tick=tick,minor=0,status=0,lost=0,declared=0,pid=222,tid=3))
    data['unload-watch.json'] = dict(Session=SESSION,Frequency=1000,Reason='release',
                                    Tick=80,WireBytes=4096,Closed=True)
    return data,rows


def exports(data,rows):
    files={k:json.dumps(v).encode() for k,v in data.items()}
    files['controls.jsonl'] = b''.join(json.dumps(x).encode()+b'\n' for x in
        [dict(clock=1,frequency=1000),*rows,dict(seal=1,seen=len(rows),buffers=2)])
    return files, {k:sha256(v).hexdigest() for k,v in files.items()}


def review(data,rows,expired=False):
    return diagnose(*exports(data,rows),session=SESSION,boot=100,role='pass',expired=expired)


class Lifecycle(unittest.TestCase):
    def test_call_and_callback_are_separate(self):
        d,r=fixture()
        out=review(d,r)
        self.assertTrue(out['paired_release'])
        self.assertFalse(out['qualified'])
        self.assertEqual(out[U]['watch'],'after_return')
        d[U+'.result.json']['HRESULT']='0x80070522'
        d[U+'.result.json']['Token'].update(State='disabled')
        q=review(d,r)
        self.assertTrue(q[U]['unregistered'])
        self.assertEqual(q[U]['hr'],'0x80070522')
        self.assertFalse(q['paired_release'])
        self.assertFalse(q[U]['api_success'])
        self.assertTrue(q[L]['api_success'])

    def test_failure_without_enter_and_no_return(self):
        d,r=fixture()
        r=[e for e in r if e['id']==5 or e['kind'] in (1,2)]
        d[U+'.result.json']['HRESULT']='0x80070005'
        q=review(d,r)
        self.assertFalse(q[U]['enter_seen'])
        self.assertTrue(q[U]['returned'])
        self.assertTrue(q[L]['end_seen'])
        d[U+'.result.json'].update(Return=None,HRESULT=None)
        q=review(d,r)
        self.assertFalse(q[U]['returned'])
        self.assertFalse(q['paired_release'])
        del d[U+'.result.json']
        q=review(d,r)
        self.assertTrue(q[U]['intent'])
        self.assertIsNone(q[U]['begin'])
        self.assertIsNone(q[U]['hr'])

    def test_missing_late_events_preserve_earlier_receipts(self):
        d,r=fixture()
        for pos in range(2,7):
            x=r[:pos]+r[7:]
            q=review(d,x)
            self.assertFalse(q['paired_release'])
            for i,k in enumerate(('enter_seen','unregister_seen','teardown_seen','unregistered','end_seen'),2):
                self.assertEqual(q[U][k],i<pos)
        for i,key in [(3,'seq'),(4,'version'),(5,'lost'),(6,'code'),(3,'tick'),(2,'pid')]:
            x=[dict(row) for row in r]
            x[i][key] = {'version':1,'seq':7,'lost':1,'code':1,'tick':90,'pid':0}[key]
            with self.subTest(i=i,key=key), self.assertRaises(ValueError):
                review(d,x)

    def test_scope_order_loss_and_independent_custody(self):
        for field,value in [('Session','b'*32),('Boot',101),('Frequency',1010),('Name',L),
                            ('Return',False),('Intent',41),('Caller','fltmc')]:
            d,r=fixture()
            d[U+'.result.json'][field]=value
            with self.assertRaises(ValueError):
                review(d,r)
        d,r=fixture()
        f,h=exports(d,r)
        f[U+'.result.json']+=b' '
        with self.assertRaises(ValueError):
            diagnose(f,h,session=SESSION,boot=100,role='pass',expired=False)
        with self.assertRaises(ValueError):
            review(d,r+[r[3]])
        d,r=fixture()
        d[L+'.intent.json']['Intent']=48
        d[L+'.result.json']['Intent']=48
        self.assertFalse(review(d,r)['paired_release'])

    def test_failure_expiry_and_call_boundaries(self):
        d,r=fixture()
        watch=d['unload-watch.json']
        for tick,mark in [(39,'before_begin'),(40,'ambiguous'),(42,'inside'),
                          (49,'ambiguous'),(50,'after_return')]:
            watch.update(Tick=tick,Reason='size',WireBytes=(68<<20)+1)
            q=review(d,r,True)
            self.assertEqual(q[U]['watch'],mark)
            self.assertFalse(q['paired_release'])
        watch['WireBytes']=1
        with self.assertRaises(ValueError):
            review(d,r,True)
        del d['unload-watch.json']
        q=review(d,r,True)
        self.assertEqual(q[U]['watch'],'unknown')
        self.assertFalse(q['paired_release'])

    def test_api_usable_without_a_projection_and_reverse(self):
        d,r=fixture()
        f,h=exports(d,r)
        del f['controls.jsonl'],h['controls.jsonl']
        q=diagnose(f,h,session=SESSION,boot=100,role='pass',expired=False,frequency=1000)
        self.assertTrue(q[U]['api_success'])
        self.assertIsNone(q[U]['enter_seen'])
        self.assertFalse(q['paired_release'])
        # A token query error or an absent return must not discard callback facts.
        d[U+'.result.json']['Token']=None
        d[L+'.result.json'].update(Return=None,HRESULT=None)
        q=review(d,r)
        self.assertEqual(q[U]['hr'],'0x00000000')
        self.assertIsNone(q[U]['token_source'])
        self.assertTrue(q[L]['end_seen'])
        self.assertEqual(q[L]['watch'],'after_begin_only')
        self.assertFalse(q['paired_release'])

    def test_tied_api_clocks_do_not_discard_numeric_error(self):
        d,r=fixture()
        d[U+'.result.json'].update(Return=40,HRESULT='0x80070005')
        q=review(d,[e for e in r if e['id']==5 or e['kind']<=2])
        self.assertEqual(q[U]['hr'],'0x80070005')
        self.assertFalse(q['paired_release'])

    def test_per_layer_partial_diagnostics_do_not_erase_the_other_layer(self):
        for cause in ('intent','precheck','clock','watch','edge','callback_missing','write_fault'):
            with self.subTest(cause=cause):
                d,r=fixture()
                if cause=='intent':
                    del d[U+'.intent.json']
                elif cause=='precheck':
                    d[U+'.result.json'].update(Begin=None,Token=None,Return=None,HRESULT=None)
                    r=[e for e in r if e['id']==5 or e['kind']<=2]
                elif cause=='clock':
                    r[2]['tick']=40
                elif cause=='watch':
                    del d['unload-watch.json']
                elif cause=='edge':
                    r[2]['code']=1
                elif cause=='callback_missing':
                    del r[3]
                else:
                    d[U+'.result.json']['Token']['Error']=5
                q=inspect_lifetime(*exports(d,r),session=SESSION,boot=100,role='pass',expired=False)
                self.assertFalse(q['paired_release'])
                self.assertTrue(q[L]['end_seen'] and q[L]['api_success'])
                if cause=='intent':
                    self.assertFalse(q[U]['intent'])
                    self.assertTrue(q[U]['api_success'])
                if cause=='clock':
                    self.assertTrue(q[U]['enter_seen'])
                    self.assertFalse(q[U]['enclosed'])
                if cause=='edge':
                    self.assertIn('callback',q[U]['faults'])
                if cause=='write_fault':
                    self.assertIn('caller',q[U]['faults'])

    def test_unknown_privilege_is_never_promoted(self):
        d,r=fixture()
        d[L+'.result.json']['Token'].update(Source='thread',State='unknown',Error=5)
        self.assertFalse(review(d,r)['paired_release'])
        d[L+'.result.json']['Token']['State']='enabled'
        with self.assertRaises(ValueError):
            review(d,r)
        d,r=fixture()
        self.assertFalse(review(d,r,True)['paired_release'])
        d['unload-watch.json']['Tick']=45
        self.assertFalse(review(d,r)['paired_release'])

    def test_empty_files_are_local_faults_after_custody(self):
        for name in (U+'.intent.json', U+'.result.json', 'unload-watch.json'):
            f,h=exports(*fixture())
            f[name]=b''
            with self.assertRaises(ValueError):
                inspect_lifetime(f,h,session=SESSION,boot=100,role='pass',expired=False)
            h[name]=sha256(f[name]).hexdigest()
            q=inspect_lifetime(f,h,session=SESSION,boot=100,role='pass',expired=False)
            self.assertFalse(q['paired_release'])
            self.assertTrue(q[L]['api_success'] and q[L]['end_seen'])
            with self.assertRaises(ValueError):
                diagnose(f,h,session=SESSION,boot=100,role='pass',expired=False)


if __name__=='__main__':
    unittest.main()
