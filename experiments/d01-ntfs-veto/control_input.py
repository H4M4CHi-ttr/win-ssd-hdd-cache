"""Join the experimental shape-only projection to an audited #114 A history.

The supervisor must independently bind both inventories, the complete SDK
decoder output, the target generation and Archive.session_id() to the original
sealed recording. The 128-bit trial tag is not the native 64-bit session.
No framing or digest alone certifies a producer. There is no guest emitter.
"""
import hashlib
import json

from extend_evidence import require
from extend_history import WRITABLE, GEOMETRY, PROPERTY, _scope, uint

# Inverse of the *closed* predicates in control_input.h. These are exact
# canonical patterns, never a dump of SystemBuffer or a default for gaps.
PATTERNS = {
    1: (WRITABLE, 0, b''),
    2: (GEOMETRY, 24, b''),
    3: (PROPERTY, 4096, bytes(12)),
    4: (PROPERTY, 28, b'\x06'+bytes(11)),
}


def bind_inputs(media, scope, manifest, raw):
    """Only recognized rows become witnesses. All controls remain in layout."""
    require(_scope(scope) and type(manifest) is dict and
            set(manifest)=={'native_session','scope','sha256'} and
            _scope(manifest['scope']) and manifest['scope']==scope and
            media.get('role')=='pass' and all(
                type(media.get(k)) is type(v) and media[k]==v for k,v in scope.items()),
            'independent scope mismatch')
    session=manifest['native_session']
    require(uint(session,1<<64) and session and type(media.get('native_session')) is int
            and media['native_session']==session and type(raw) is bytes and 0<len(raw)<=1<<20
            and hashlib.sha256(raw).hexdigest()==manifest['sha256'],'unbound control projection')
    pairs=media['layout']['pairs']
    require(type(pairs) is list and len(pairs)<=32768,'native census')
    census=[r for r in pairs if r['major']==14]
    try:
        rows=json.loads(raw)
    except (ValueError,RecursionError) as exc:
        raise ValueError('invalid control shape data') from exc
    require(type(rows) is list and 0<len(census)==len(rows),'incomplete control census')
    witnesses=[]
    seen=set()
    previous=-1
    for row,ref in zip(rows,census,strict=True):
        require(type(row) is list and len(row)==8 and all(uint(x,1<<64) for x in row)
                and all(uint(x) for x in row[3:]),'shape fields')
        native,request,submit,code,flags,n,cap,shape=row
        require(native==session and request and request not in seen and str(request)==ref['id']
                and uint(ref['submit']) and previous<submit==ref['submit']
                and uint(ref['stack_flags'],256) and flags==ref['stack_flags']
                and uint(ref['control']) and code==ref['control']
                and uint(ref['minor']) and ref['minor']==0,'not the same submitted control')
        previous=submit
        seen.add(request)
        if shape==0:
            continue  # deliberately left unclassified in inspect_controls
        require(shape in PATTERNS, 'unknown schema tag')
        expected,capacity,pattern=PATTERNS[shape]
        require((code,n,cap)==(expected,len(pattern),capacity),'conflicting shape')
        witnesses.append(dict(scope=scope.copy(),id=str(request),submit=submit,
                              control=code,input_length=n,output_length=cap,request=pattern))
    return witnesses
