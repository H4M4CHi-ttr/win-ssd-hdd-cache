"""#114, offline only. Exact facts within an externally authenticated recording.

The caller must supply the complete list from a successful same-LU WRITE(10)
decoder and the actual pre/post GROW samples, not hand-selected hashes. None
of these projections establishes custody, transport completeness or a B permit.
"""
from hashlib import sha256
import re
import struct

from extend_evidence import EXTEND, QUERY, FIELDS, extension_input, geometry, require

MIB = 1 << 20
MARKS = (56*MIB, 60*MIB)
WRITABLE, GEOMETRY, PROPERTY = 0x70024, 0x70000, 0x2d1400
QUERIES = {WRITABLE: 'IS_WRITABLE', GEOMETRY: 'GET_DRIVE_GEOMETRY',
           PROPERTY: 'STORAGE_QUERY_PROPERTY'}


def uint(n, limit=1 << 32):
    return type(n) is int and 0 <= n < limit


def digest(data):
    return sha256(data).hexdigest().upper()


def observed_prefix(arm):
    """Recognize the stopped A prefix without manufacturing either missing End.

    Requires separately authenticated scope, ETL decoder and instance samples.
    Deliberately not a partial-input fallback for positive() or compare().
    """
    a, rows = arm['app'], arm['rows']
    require(a['complete'] is False and a['role']==arm['role']=='pass' and
            type(a['boot']) is type(arm['boot']) is int and a['boot']==arm['boot']>0 and
            re.fullmatch('[0-9a-f]{32}', arm['session']) and int(arm['session'],16) and
            a['session']==arm['session'] and arm['before']==arm['after']==['D01Veto','D01Witness'],
            'wrong prefix scope')
    require(all(uint(a[k]) for k in ('pid','tid','calls','code','frequency','error','bytes'))
            and a['calls']==1 and a['same_handle'] is True and a['pid'] and a['tid']
            and a['success'] is True and a['error']==a['bytes']==0 and a['code']==EXTEND
            and uint(arm['hz']) and a['frequency']==arm['hz']>0 and type(a['payload']) is bytes
            and a['payload']==extension_input(a['anchor'],a['before']), 'wrong issuer')
    before, after = geometry(a['before'],33), geometry(a['after'],33)
    require(before[0]==after[0] and after[1]-before[1]==2048 and after[2]-before[2]==256,
            'no measured growth')
    t=a['ticks']
    require(type(t) is list and len(t)==10 and all(uint(x,1<<63) for x in t) and t[-1]==0
            and all(0<x<y for x,y in zip(t[:8],t[1:9])), 'different incomplete window')
    require(type(rows) is list and len(rows)==10 and all(type(r) is dict and set(r)==FIELDS and
            all(uint(z,1<<63) for z in r.values()) and
            (r['version'],r['size'],r['minor'],r['lost'],r['status'])==(1,32,0,0,0)
            for r in rows),'prefix records')
    seq={}
    for role in (5,6):
        rr=sorted((r for r in rows if r['id']==role),key=lambda r:r['seq'])
        require([r['seq'] for r in rr]==list(range(1,6)) and
                [(r['kind'],r['code'],r['declared']) for r in rr]==
                [(1,0,0),(2,0,0),(3,QUERY,0),(3,EXTEND,8),(3,QUERY,0)] and
                0<rr[0]['tick']<t[0]<rr[1]['tick']<t[1], 'prefix lifecycle')
        for i,r in zip((2,4,6),rr[2:],strict=True):
            require((r['pid'],r['tid'])==(a['pid'],a['tid']) and
                    t[i]+1<r['tick']<t[i+1]-1, 'wrong window')
        seq[role]=rr
    require(seq[5][1]['tick']<seq[6][1]['tick'] and
            all(seq[6][i]['tick']<seq[5][i]['tick'] for i in (2,3,4)), 'order')
    return dict(ntfs_growth_bytes=2048*512, observed_lower_visits=1,
                ready_for_comparison=False, qualified=False)


def mbr_history(before, after, writes, first_marker):
    """Recognize the measured initialization profile, including two early zeros.

    This deliberately holds other plausible layouts, sector sizes and orders.
    CHS is pinned to this fixture. The nonempty bootstrap is compared byte
    for byte to the independent snapshot, never inferred from the signature.
    """
    for image, end_chs, sectors in ((before, b'\x34\x30\x04', 65536),
                                    (after, b'\x55\x11\x04', 67584)):
        require(type(image) is bytes and len(image) == 4096 and any(image[:440])
                and any(image[440:444]) and image[444:451] == bytes.fromhex('00000020210007')
                and image[451:454] == end_chs and image[454:462] == struct.pack('<II', 2048, sectors)
                and not any(image[462:510]) and image[510:512] == b'\x55\xaa'
                and not any(image[512:]), 'invalid single MBR')
    require(before[:451] == after[:451], 'signature or bootstrap changed')
    require(type(writes) is list and 9 <= len(writes) <= 65536 and uint(first_marker),
            'unbounded write history')
    signature = bytes(440) + before[440:444] + bytes(66) + b'\x55\xaa'
    empty = before[:446] + bytes(64) + before[510:512]
    expected = [digest(b) for b in (signature, empty, before[:512], before[:512], after[:512])]
    zero = digest(bytes(512))
    prior_frame = prior_sn = -1
    barrier = 0
    lba0, early = [], []
    counts = [0, 0]
    pre = 0
    for row in writes:
        require(type(row) is dict and all(uint(row.get(k)) for k in
                ('begin','end','sn','tag','size','offset','r2t')) and
                type(row.get('digest')) is str and re.fullmatch('[A-F0-9]{64}',row['digest']),
                'invalid write record')
        start, end = row['begin'], row['end']
        off, length = row['offset'], row['size']
        require(0 < start < end and prior_frame < start and prior_sn < row['sn'] and
                0 < length <= 256*1024 and length % 512 == off % 512 == 0, 'order or alignment')
        prior_frame, prior_sn = start, row['sn']
        if start > first_marker:
            require(MIB <= off and off + length <= 34*MIB, 'post-preparation extent')
            continue
        require(end < first_marker, 'overlaps marker')
        pre += 1
        stage = len(lba0)
        if off == 0:
            require(stage < 5 and start > barrier and length == 512 and
                    row['digest'] == expected[stage], 'different or unordered MBR')
            if stage == 2:
                require(len(early) == 2, 'initial zero writes missing')
            lba0.append(start)
            last_sector_end = end
        elif stage == 2:
            require(len(early) < 2 and start > barrier and length == 512 and
                    off == (MIB, MIB+32768)[len(early)] and row['digest'] == zero,
                    'unexpected write before first partition')
            early.append(start)
        else:
            require(stage in (3,4) and start > last_sector_end and MIB <= off and
                    off + length <= 33*MIB, 'unbound initialization')
            counts[stage-3] += 1
        barrier = max(barrier, end)
    require(len(lba0)==5 and all(counts) and any(
        r['offset']==MIB and lba0[2]<r['begin']<lba0[4] for r in writes),
        'incomplete 32 to 33 MiB preparation')
    return dict(lba0=lba0, zero_writes=early, preparation_writes=pre,
                all_writes=len(writes), media_unchanged=None)


def _scope(scope):
    return (type(scope) is dict and set(scope)=={'boot','session','target','archive'} and
            uint(scope['boot'],1<<63) and scope['boot']>0 and all(
                type(scope[k]) is str and re.fullmatch('[a-f0-9]{%d}' % n,scope[k]) and
                int(scope[k],16) for k,n in [('session',32),('target',64),('archive',64)]))


def _shape(code, evidence):
    """Witness data must be from the same submission, before forwarding.

    This deliberately admits only two fixed standard property queries with
    all-zero parameters and known output capacities. No completion buffer read.
    """
    n, cap, raw = (evidence.get(k) for k in ('input_length','output_length','request'))
    if not (uint(n) and uint(cap) and type(raw) is bytes and len(raw)==n):
        return None
    if code == WRITABLE and n == cap == 0:
        return 'no buffers'
    if code == GEOMETRY and n == 0 and cap == 24:
        return 'DISK_GEOMETRY'
    if code == PROPERTY and n == 12:
        prop, kind, extra = struct.unpack('<III',raw)
        if kind == extra == 0:
            return {(0,4096):'StorageDeviceProperty',
                    (6,28):'StorageAccessAlignmentProperty'}.get((prop,cap))
    return None


def inspect_controls(media, scope=None, witnesses=None):
    """Report every control. Never infer absent bytes, target or effect.

    Scope and witnesses, if present, must be independently verified projections
    from the same probe, not issuer intent. A matching shape and terminal status
    are separate observations. Unknown controls and failures remain holds.
    """
    pairs=media['layout']['pairs']
    require(type(pairs) is list and len(pairs)<=32768,'control census')
    evidence={}
    if witnesses is not None:
        require(_scope(scope) and media.get('role')=='pass' and all(
                type(media.get(k)) is type(v) and media[k]==v for k,v in scope.items()),
                'witnesses from another media capture')
        require(_scope(scope) and type(witnesses) is list and len(witnesses)<=len(pairs),
                'unbound witness')
        for w in witnesses:
            require(type(w) is dict and set(w)==set(
                'scope id submit control input_length output_length request'.split()) and
                _scope(w['scope']) and w['scope']==scope and type(w['id']) is str and
                w['id'] not in evidence and uint(w['submit']) and uint(w['control']),
                'ambiguous witness')
            evidence[w['id']]=w
    controls=[]
    for row in pairs:
        if row['major']!=14:
            continue
        key,code=row['id'],row['control']
        require(type(key) is str and uint(row['status']) and (code is None or uint(code)),
                'invalid control')
        w=evidence.pop(key,None)
        if w is not None:
            require((w['submit'],w['control'])==(row['submit'],code),'other operation')
        shape=_shape(code,w) if w is not None else None
        matched=(shape is not None and row['minor']==0 and row['status']==0 and
                 row['phase']=='inside' and all(row[k] is None for k in ('length','offset','information')))
        controls.append(dict(id=key,code=code,query=QUERIES.get(code),shape=shape,
                             status=row['status'],matched=matched,effect=None))
    require(not evidence,'orphan witness')
    return controls


def native_control(media, scope=None, witnesses=None):
    """Positive-arm native census only. Reject any unresolved control.

    This cannot replace the separate zero-write check in the guarded arm.
    """
    layout, boundary=media['layout'],media['boundary']
    rows,stop=layout['pairs'],boundary['stop']
    native=layout['native']
    require(type(rows) is list and 2<=len(rows)<=32768,'wrong native population')
    count=2*len(rows)
    require(layout['marker_offsets']==list(MARKS) and native==boundary['native']
            and native['record_count']==str(count) and native['terminal_received'] is True
            and native['retained_records_reconciled'] is True and stop['pending']==[]
            and stop['produced']==stop['drained']==count,'incomplete stop')
    ids=set()
    seq=[]
    markers={}
    for row in rows:
        i,j=row['submit'],row['completion']
        require(uint(i) and uint(j) and i<j<count and type(row['id']) is str and
                re.fullmatch('[1-9][0-9]{0,19}',row['id']) and int(row['id']) < 1<<64
                and row['id'] not in ids and all(uint(row[k],256) for k in ('major','minor','stack_flags'))
                and row['minor']==0 and uint(row['status']) and row['status']==0,
                'unknown or failed pair')
        ids.add(row['id'])
        seq.extend((i,j))
        if row['major']==14:
            continue
        require(row['control'] is None, 'control on non-control')
        if row['major']==9:
            require(row['offset'] is None and row['length'] is None and
                    (row['information'] is None or (uint(row['information']) and row['information']==0)),
                    'flush shape')
            continue
        at,n=row['offset'],row['length']
        require(row['major'] in (3,4) and uint(at) and uint(n) and n>0 and at+n<=64*MIB
                and uint(row['information']) and row['information']==n,'invalid range')
        if row['major']==4:
            require(MIB<=at and at+n<=34*MIB,'outside extended data area')
        for offset,label in zip(MARKS,('begin','end')):
            if at<offset+4096 and offset<at+n:
                require(label not in markers and (at,n,row['phase'])==(offset,4096,label),
                        'marker conflict')
                markers[label]=(i,j)
    require(sorted(seq)==list(range(count)) and len(markers)==2 and
            markers['begin'][1]<markers['end'][0],'missing pair or boundary')
    for row in rows:
        i,j=row['submit'],row['completion']
        begin,end=markers['begin'],markers['end']
        phase=('begin' if (i,j)==begin else 'end' if (i,j)==end else
               'before' if j<begin[0] else 'after' if i>end[1] else
               'inside' if begin[1]<i<j<end[0] else None)
        require(phase and row['phase']==phase and
                (row['major']!=4 or phase in ('inside','after')), 'boundary ambiguity')
    controls=inspect_controls(media,scope,witnesses)
    require(all(c['matched']for c in controls),'unverified control input')
    return dict(pair_count=len(rows),writes=sum(row['major']==4 for row in rows),
                controls=controls,media_unchanged=None)
