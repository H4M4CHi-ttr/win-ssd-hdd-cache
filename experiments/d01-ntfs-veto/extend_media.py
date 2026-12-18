"""Offline evidence for the two AC3_STATE samples on the same tmpfs LU.

The caller must verify the image, raw hashes, dispatch record, one session,
capture completeness, transport reassembly, marker order and restoration.
This module cannot attest a supplied report. It never issues I/O.
"""
from collections import Counter
import re

from extend_evidence import require

SIZE = 64 << 20
MARKS = [56 << 20, 60 << 20]
LUN = '0001000000000000'
CTRL = '0000000000000000'
STATE = re.compile(r'AC3_STATE (PRE|POST) ([0-9a-f]{32}) '
                   r'([0-9a-f]{8}(?:-[0-9a-f]{4}){3}-[0-9a-f]{12}) ([1-9][0-9]*) '
                   r'([0-9]+):([1-9][0-9]*):67108864:([0-9]+):512:600 ([0-9a-f]{64})')


def _samples(arm, data):
    for k in ('session','boot','role'):
        require(data[k] == arm[k] and type(data[k]) is type(arm[k]), 'wrong interval')
    # L1 monotonic receipts, never compare guest QPC to helper/host clocks.
    # Start acknowledged, first marker complete, PRE returned, issuer released,
    # issuer finished, POST returned, last marker complete, stop acknowledged.
    times=data['order']
    require(type(times) is list and len(times)==8 and all(type(t) is int and 0<t<2**63 for t in times)
            and all(a<b for a,b in zip(times,times[1:])), 'missing boundary')
    snapshots=[]
    for stage in ('PRE','POST'):
        m=STATE.fullmatch(data[stage])
        require(m and m[1]==stage and m[2]==arm['session'] and
                0 < int(m[7]) <= SIZE//512, 'missing or malformed allocated image')
        snapshots.append(m.groups())
    pre,post=snapshots
    require(pre[1:6]==post[1:6], 'target changed')
    return pre[-1]==post[-1], pre[-2]==post[-2]


def _native(layout, boundary):
    pairs=layout['pairs']
    native=layout['native']
    count=2*len(pairs)
    require(type(pairs) is list and 4<=count<=65536 and layout['marker_offsets']==MARKS and
            native==boundary['native'] and native['terminal_received'] is True and
            native['retained_records_reconciled'] is True and native['record_count']==str(count),
            'incomplete P04 recording')
    stop=boundary['stop']
    require(stop['pending']==[] and stop['produced']==stop['drained']==count,'unresolved stop')
    indices,ids,markers=[],set(),{}
    for r in pairs:
        i,j=r['submit'],r['completion']
        require(type(i) is int and type(j) is int and 0<=i<j<count and
                type(r['id']) is str and r['id'] not in ids and
                type(r['major']) is int and r['minor']==0 and r['status']==0 and
                r['control'] is None, 'uncertain P04 operation')
        ids.add(r['id'])
        indices.extend([i,j])
        if r['major']==9:  # IRP_MJ_FLUSH_BUFFERS
            require(r['offset'] is None and r['length'] is None and r['information'] in (None,0)
                    and r['phase'] not in ('begin','end'), 'flush shape')
            continue
        require(r['major']==3, 'write or unclassified P04 request')
        addr,n=r['offset'],r['length']
        require(type(addr) is int and type(n) is int and addr>=0 and n>0 and
                addr+n<=SIZE and r['information']==n, 'unresolved READ')
        for key,phase in zip(MARKS,('begin','end')):
            if addr<key+4096 and key<addr+n:
                require((addr,n,r['phase'])==(key,4096,phase) and key not in markers, 'P04 markers')
                markers[key]=(i,j)
    require(sorted(indices)==list(range(count)) and markers[MARKS[0]][1]<markers[MARKS[1]][0],
            'P04 gap or order')


def _wire(census):
    # Consume ALL rows from the independent AC3 inspect_tasks output. The
    # validated input includes login/identity, capacity and terminal responses.
    tasks=census['tasks']
    require(census['issues']==[] and type(tasks) is list and 2<=len(tasks)<=65536 and
            Counter(t['operation'] for t in tasks)==census['total'], 'wire gap')
    marks={}
    inquiry = capacity = False
    for task in tasks:
        lun=task['lun']
        c=bytes.fromhex(task['cdb'])
        start,stop=task['first_frame'],task['last_frame']
        require(len(c)==16 and lun in (CTRL,LUN) and task['issues']==[] and
                type(start) is int and type(stop) is int and 0 < start < stop,'wire task')
        label=task['operation']
        if label=='READ(10)':
            addr=int.from_bytes(c[2:6],'big')*512
            n=int.from_bytes(c[7:9],'big')*512
            require(lun==LUN and c[:2]==b'\x28\0' and not c[6] and c[9:]==bytes(7)
                    and 0<n and addr+n<=SIZE and task['data_bytes']==n and
                    task['status']==task['residual_flags']==task['residual']==0
                    and not task['sense_data'], 'read completion')
            for key in MARKS:
                if addr<key+4096 and key<addr+n:
                    require((addr,n)==(key,4096) and key not in marks,'wire marker overlap')
                    marks[key]=(start,stop)
        else:
            # Also require the audited CDB class and bytes to agree.
            permitted = {
                'INQUIRY': c[0]==0x12 and c[5:]==bytes(11) and not c[3] and c[4]>0 and
                    ((c[1],c[2])==(0,0) or (c[1]==1 and c[2] in (0,128,131,176,177,178))),
                'REPORT LUNS': lun==CTRL and c[0]==0xa0 and c[1:6]==bytes(5) and
                    int.from_bytes(c[6:10],'big') in (16,24) and c[10:]==bytes(6),
                'READ CAPACITY(10)': lun==LUN and c==b'\x25'+bytes(15),
                'READ CAPACITY(16)': lun==LUN and c==bytes.fromhex('9e100000000000000000000000200000'),
                'MODE SENSE(6)': lun==LUN and c[:2]==b'\x1a\0' and c[2] in (8,10,28,63,72)
                    and not c[3] and c[4]>0 and c[5:]==bytes(11),
                'SYNCHRONIZE CACHE(10)': lun==LUN and c==b'\x35'+bytes(15),
            }
            require(permitted.get(label,False), 'changing or unknown command')
            if lun==LUN and task['status']==0 and not task['sense_data']:
                if label=='INQUIRY' and c[1:3]==bytes(2) and task['data_bytes']>=36:
                    inquiry=True
                if label in ('READ CAPACITY(10)','READ CAPACITY(16)') and (
                        task['data_bytes']==(8 if c[0]==0x25 else 32)
                        and task['residual_flags']==task['residual']==0):
                    capacity=True
    require(inquiry and capacity,'missing LU identity or size census')
    require(marks[MARKS[0]][1]<marks[MARKS[1]][0], 'marker order')


def evaluate(arm, evidence):
    """True only means no change detected within this verified RAM window."""
    result=dict(same_image=None,same_allocation=None,media_unchanged=None)
    try:
        equal,blocks=_samples(arm,evidence)
        result.update(same_image=equal,same_allocation=blocks)
        if not equal:
            result['media_unchanged']=False
        _native(evidence['layout'],evidence['boundary'])
        _wire(evidence['wire'])
        if equal and blocks:
            result['media_unchanged']=True
    except (TypeError,KeyError,IndexError,ValueError,OverflowError):
        result['media_hold']='incomplete, ambiguous, or potential change'
    return result
