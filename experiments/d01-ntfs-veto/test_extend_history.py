"""Closed fixtures for #114. No private sector contents, machine names or guest calls."""
import hashlib
import json
from copy import deepcopy
from pathlib import Path
import struct
import sys
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parent))
from extend_history import mbr_history, inspect_controls, native_control, observed_prefix
from test_extend_pair import fixture
from extend_pair import positive
from control_input import bind_inputs

M = 1 << 20


def example():
    def mbr(size):
        b = bytearray(4096)
        b[:6] = b'CUSTOM'
        b[440:444] = b'abcd'
        b[446:451] = bytes([0, 32, 33, 0, 7])
        b[451:454] = bytes([52, 48, 4] if size == 32 else [85, 17, 4])
        struct.pack_into('<II', b, 454, 2048, size * 2048)
        b[510:512] = b'\x55\xaa'
        return bytes(b)

    a, b = mbr(32), mbr(33)
    first = bytes(440) + a[440:444] + bytes(66) + a[510:512]
    blank = a[:446] + bytes(64) + a[510:512]
    rows = []
    for i, (at, data) in enumerate([(0, first), (0, blank), (M, bytes(512)),
            (M+32768, bytes(512)), (0, a[:512]), (M, b'F'*512), (0, a[:512]),
            (M+512, b'N'*512), (0, b[:512]), (M, b'W'*512)], 1):
        rows.append(dict(begin=i*3, end=i*3+1, tag=i, sn=i, r2t=0, size=len(data),
                         offset=at, digest=hashlib.sha256(data).hexdigest().upper()))
    return a, b, rows, 29


class History(unittest.TestCase):
    def test_measured_growth_and_lower_visit_never_release_an_incomplete_arm(self):
        p=fixture(False)
        p['app']['complete']=False
        p['app']['ticks'][-1]=0
        p['rows']=[x for x in p['rows'] if x['seq']<=5]
        fact=observed_prefix(p)
        self.assertEqual((fact['ntfs_growth_bytes'],fact['observed_lower_visits']),(M,1))
        self.assertFalse(fact['ready_for_comparison'])
        self.assertFalse(positive(p)['ready_for_comparison'])
        for f in (lambda a:a['rows'].pop(8),lambda a:a['rows'][-2].update(tid=0),
                  lambda a:a['rows'][3].update(lost=1),lambda a:a['app'].update(success=False),
                  lambda a:a['app'].update(after=a['app']['before']),
                  lambda a:a['rows'][8].update(tick=a['app']['ticks'][4]),
                  lambda a:a.update(boot=22)):
            changed=deepcopy(p)
            f(changed)
            with self.assertRaises(ValueError):
                observed_prefix(changed)

    def test_strict_sequence(self):
        a,b,rows,first = example()
        self.assertEqual(mbr_history(a,b,rows,first)['lba0'], [3,6,15,21,27])
        self.assertEqual(mbr_history(a,b,rows,first)['zero_writes'], [9,12])
        self.assertIsNone(mbr_history(a,b,rows,first)['media_unchanged'])

    def test_not_a_prefix_or_a_length_allowlist(self):
        a,b,rows,first = example()
        def bad(i, sector):
            changed = deepcopy(rows)
            changed[i]['digest'] = hashlib.sha256(sector).hexdigest().upper()
            with self.assertRaises(ValueError):
                mbr_history(a,b,changed,first)
        for i in (0,1,4,6,8):
            for byte in (0,440,444,446,450,458,462,510):
                alt = bytearray([bytes(440)+a[440:444]+bytes(66)+a[510:512],
                       a[:446]+bytes(64)+a[510:512],a[:512],a[:512],b[:512]][(0,1,4,6,8).index(i)])
                alt[byte] ^= 1
                bad(i, alt)
        bad(2, bytes(511)+b'x')
        bad(3, bytes(511)+b'y')
        for i in range(9):
            short = rows[:i]+rows[i+1:]
            with self.assertRaises(ValueError):
                mbr_history(a,b,short,first)
        for i,j in ((0,1),(1,2),(2,3),(4,8),(6,8),(1,4)):
            mixed = deepcopy(rows)
            for field in ('digest','offset'):
                mixed[i][field],mixed[j][field] = mixed[j][field],mixed[i][field]
            with self.assertRaises(ValueError):
                mbr_history(a,b,mixed,first)

    def test_extra_writes_and_snapshot_drift(self):
        a,b,rows,first = example()
        for field,value,index in [('offset',M+512,2),('size',4096,1),('end',15,3),
                ('offset',0,9),('offset',512,5),('offset',33*M,5),('offset',34*M,9),
                ('begin',True,0),('sn',1,4),('end',first,8),('begin',4,1)]:
            alt=deepcopy(rows)
            alt[index][field]=value
            with self.assertRaises(ValueError):
                mbr_history(a,b,alt,first)
        alt=deepcopy(rows)
        alt.insert(6,dict(rows[8],begin=19,end=20,sn=100))
        with self.assertRaises(ValueError):
            mbr_history(a,b,alt,first)
        for j in (0,440,444,450,451,455,459,467,511,700):
            alt=bytearray(b)
            alt[j]^=1
            with self.assertRaises(ValueError):
                mbr_history(a,bytes(alt),rows,first)


def observed():
    # Relative order and scalar controls from the held 15-pair window.
    codes={2:(0x70024,0),3:(0x70000,0),4:(0x2d1400,0),5:(0x2d1400,0xc0000001),
           6:(0x2d1400,0),7:(0x2d1400,0xc0000010),12:(0x2d1400,0xc0000010)}
    pairs=[]
    for i in range(1,16):
        code,status=codes.get(i,(None,0))
        major=14 if code else 9 if i==14 else 4 if i in (10,11,13) else 3
        pos,n={1:(56*M,4096),8:(12230656,1536),9:(M,512),10:(35651072,512),
               11:(M,512),13:(10199040,4096),15:(60*M,4096)}.get(i,(None,None))
        pairs.append(dict(id=str(i),submit=2*i-2,completion=2*i-1,major=major,minor=0,
                          control=code,status=status,phase={1:'begin',15:'end'}.get(i,'inside'),
                          offset=pos,length=n,information=n,stack_flags=0 if i in (2,12) else 2))
    native=dict(record_count='30',terminal_received=True,retained_records_reconciled=True)
    return dict(layout=dict(marker_offsets=[56*M,60*M],native=native,pairs=pairs),
                boundary=dict(native=deepcopy(native),stop=dict(pending=[],produced=30,drained=30)))


def scoped():
    m=observed()
    scope=dict(boot=1,session='1'*32,target='a'*64,archive='b'*64)
    m.update(role='pass', **scope)
    seen=[]
    for r in m['layout']['pairs']:
        if r['major']!=14:
            continue
        r['status']=0
        raw,cap={0x70024:(b'',0),0x70000:(b'',24),0x2d1400:(struct.pack('<III',6,0,0),28)}[r['control']]
        seen.append(dict(scope=scope.copy(),id=r['id'],submit=r['submit'],control=r['control'],
                         input_length=len(raw),output_length=cap,request=raw))
    return m,scope,seen


class Controls(unittest.TestCase):
    def test_wdk_shape_receipts_are_scoped_and_failures_stay_separate(self):
        m,scope,_=scoped()
        raw=Path(__file__).with_name('synthetic-control-input.json').read_bytes()
        m['native_session']=114
        ledger=dict(scope=scope.copy(),native_session=114,sha256=hashlib.sha256(raw).hexdigest())
        linked=bind_inputs(m,scope,ledger,raw)
        q=inspect_controls(m,scope,linked)
        self.assertEqual([x['shape'] for x in q],[
            'no buffers','DISK_GEOMETRY','StorageDeviceProperty',
            *(['StorageAccessAlignmentProperty']*4)])
        self.assertEqual(native_control(m,scope,linked)['pair_count'],15)
        for a,b in zip(m['layout']['pairs'],observed()['layout']['pairs'],strict=True):
            a['status']=b['status']
        q=inspect_controls(m,scope,linked)
        self.assertEqual([x['id'] for x in q if not x['matched']],['5','7','12'])
        self.assertTrue(all(x['effect'] is None for x in q))
        with self.assertRaises(ValueError):
            native_control(m,scope,linked)
        with self.assertRaises(ValueError):
            bind_inputs(m,scope,ledger,raw+b' ')
        with self.assertRaises(ValueError):
            bind_inputs(m,scope,dict(ledger,native_session=115),raw)
        with self.assertRaises(ValueError):
            bind_inputs(m,scope,dict(ledger,scope=dict(scope,boot=2)),raw)

    def test_strict_shape_channel_never_recovers_an_unknown_input(self):
        m,scope,_=scoped()
        m['native_session']=114
        rows=json.loads(Path(__file__).with_name('synthetic-control-input.json').read_bytes())
        def attempt(v):
            raw=json.dumps(v).encode()
            ledger=dict(scope=scope,native_session=114,sha256=hashlib.sha256(raw).hexdigest())
            return bind_inputs(m,scope,ledger,raw)
        for v in [rows[1:],rows+rows[:1],rows[::-1],[],[None],rows+[rows[1]]]:
            with self.assertRaises(ValueError):
                attempt(v)
        for i,value in enumerate([115,9,5,0x70000,3,11,28,4]):
            bad=deepcopy(rows)
            bad[2][i]=value
            with self.assertRaises(ValueError):
                attempt(bad)
        for value in [True,-1,2**32,8]:
            bad=deepcopy(rows)
            bad[2][-1]=value
            with self.assertRaises(ValueError):
                attempt(bad)
        rows[2][-1]=0
        holds=attempt(rows)
        self.assertFalse(inspect_controls(m,scope,holds)[2]['matched'])
        with self.assertRaises(ValueError):
            native_control(m,scope,holds)

    def test_original_missing_inputs_stay_held(self):
        m=observed()
        a=inspect_controls(m)
        self.assertEqual([x['id'] for x in a],['2','3','4','5','6','7','12'])
        self.assertEqual([x['status'] for x in a if x['status']], [0xc0000001,0xc0000010,0xc0000010])
        self.assertFalse(any(x['matched'] for x in a))
        with self.assertRaises(ValueError):
            native_control(m)
        m,_,_=scoped()
        with self.assertRaises(ValueError):
            native_control(m)

    def test_narrow_positive_and_negative_witnesses(self):
        m,scope,seen=scoped()
        good=native_control(m,scope,seen)
        self.assertEqual((good['pair_count'],good['writes'],len(good['controls'])),(15,3,7))
        self.assertIsNone(good['media_unchanged'])
        for k,v in [('boot',2),('target','b'*64),('session','2'*32),('archive','c'*64)]:
            other=dict(scope, **{k:v})
            with self.assertRaises(ValueError):
                native_control(m,other,[dict(x,scope=other) for x in seen])
            changed=deepcopy(seen)
            changed[0]['scope'][k]=v
            with self.assertRaises(ValueError):
                native_control(m,scope,changed)
        for i,k,v in [(0,'output_length',1),(1,'output_length',23),(2,'input_length',8),
                (2,'request',struct.pack('<III',6,0,1)),(2,'request',struct.pack('<III',6,1,0)),
                (2,'request',struct.pack('<III',49,0,0)),(2,'request',bytes(8)),
                (2,'output_length',True),(2,'submit',7),(2,'id','6'),(1,'control',0x70024)]:
            changed=deepcopy(seen)
            changed[i][k]=v
            with self.assertRaises(ValueError):
                native_control(m,scope,changed)
        for changed in [seen[:-1],seen+seen[:1],[],None]:
            with self.assertRaises(ValueError):
                native_control(m,scope,changed)
        for code in [0x7c0d0,0x2d9404,0x70050]:
            alt=deepcopy(m)
            alt['layout']['pairs'][1]['control']=code
            with self.assertRaises(ValueError):
                native_control(alt,scope,[dict(seen[0],control=code)]+seen[1:])

    def test_no_failure_gap_or_marker_waiver(self):
        for i,k,v in [(4,'status',0xc0000001),(6,'status',0xc0000010),(1,'minor',1),
                (1,'information',0),(1,'stack_flags',256),(7,'completion',14),
                (1,'id','1'),(8,'offset',56*M),(9,'phase','before'),(9,'information',0),
                (9,'offset',34*M),(14,'length',512),(13,'phase','end')]:
            m,scope,seen=scoped()
            m['layout']['pairs'][i][k]=v
            with self.assertRaises(ValueError):
                native_control(m,scope,seen)
        m,scope,seen=scoped()
        m['boundary']['stop']['pending']=[1]
        with self.assertRaises(ValueError):
            native_control(m,scope,seen)


if __name__=='__main__':
    unittest.main()
