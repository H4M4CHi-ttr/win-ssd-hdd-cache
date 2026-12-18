"""#114 offline check. Never starts an arm or returns product authority.

Only use data from a separately checked custody record. Operator identity,
binding, actual filter order, image digests and session ownership must come
from that record, not from the requested INF order or the app's intent.
"""
import base64
import hashlib
import json
import re

from extend_evidence import EXTEND, QUERY, FIELDS, require, review_denial, review_pass
from extend_media import evaluate


def _unique(items):
    out = {}
    for k, v in items:
        require(k not in out, 'duplicate JSON key')
        out[k] = v
    return out


def read_stream(raw):
    """One complete stdout of the paired SDK reader after checking exit 0."""
    require(type(raw) is bytes and 0 < len(raw) <= 1 << 20 and raw.endswith(b'\n'), 'stream')
    lines = raw.splitlines()
    require(2 <= len(lines) <= 2050, 'row count')
    first, *rows, last = (json.loads(line, object_pairs_hook=_unique) for line in lines)
    for r in (first, *rows, last):
        require(type(r) is dict and all(type(v) is int for v in r.values()), 'scalar records')
    require(set(first) == {'clock', 'frequency'} and first['clock'] == 1
            and 0 < first['frequency'] < 1 << 32, 'not QPC')
    require(set(last) == {'seal', 'seen', 'buffers'} and last['seal'] == 1
            and last['seen'] == len(rows) and last['buffers'] > 0, 'unsealed')
    require(all(set(r) == FIELDS and r['id'] in (4, 5, 6) for r in rows), 'unexpected provider')
    return first['frequency'], rows


def _observed_order(instances):
    # The outer reader supplies all observed rows for the bound volume in
    # actual top-down order. Require adjacency, one frame and fixed names.
    require(type(instances) is list and 2 <= len(instances) <= 128, 'instance list')
    for r in instances:
        require(type(r) is list and len(r)==3 and all(type(s) is str and s for s in r[:2])
                and type(r[2]) is int and 0 <= r[2] < 2**32, 'instance row')
    found=[(i,r) for i,r in enumerate(instances) if r[0].casefold() in ('d01veto','d01witness')]
    require(len(found)==2, 'instance multiplicity')
    (i,u),(j,l)=found
    require(j==i+1 and u[0].isascii() and l[0].isascii()
            and u[0].lower()=='d01veto' and u[1]=='226487.931'
            and l[0].lower()=='d01witness' and l[1]=='226487.930' and u[2]==l[2],
            'not adjacent')
    return ['D01Veto','D01Witness']


def receipt(raw, stream, context):
    """Decode a verified pair of exports. No authority from self-declared hashes."""
    require(type(raw) is bytes and 0 < len(raw)<=16384, 'issuer size')
    hz, rows=read_stream(stream)
    require(type(context) is dict and
            hashlib.sha256(raw).hexdigest()==context.get('app_sha256') and
            hashlib.sha256(stream).hexdigest()==context.get('projection_sha256'), 'export digest')
    app=json.loads(raw, object_pairs_hook=_unique)
    require(type(app) is dict and set(app)==set(
        'role session boot complete calls pid tid frequency code success error bytes same_handle '
        'payload anchor before after ticks'.split()), 'issuer schema')
    require(app['complete'] is True and app['role'] in ('deny','pass') and
            all(app[k]==context.get(k) for k in ('role','session','boot')) and
            type(app['boot']) is int and app['boot']>0 and type(context['boot']) is int and
            type(app['session']) is str and re.fullmatch('[0-9a-f]{32}',app['session']) and
            int(app['session'],16) and type(app['ticks']) is list, 'issuer scope')
    require(context.get('before')==context.get('after'), 'changed instances')
    order=_observed_order(context.get('before'))
    _observed_order(context.get('after'))
    def field(text):
        require(type(text) is str, 'binary field')
        return base64.b64decode(text,validate=True)
    for key in ('anchor','before','after'):
        require(type(app[key]) is list and len(app[key])==2, 'geometry pair')
        app[key]=tuple(map(field,app[key]))
    app['payload']=field(app['payload'])
    return dict(app=app,rows=rows,hz=hz,role=app['role'],boot=app['boot'],
                session=app['session'],before=order,after=order)


def _lower(app, upper, lower):
    # A lower pre-op is one visit to this instance, not an NTFS completion.
    require(len(lower) in (6, 7), 'missing or extra lower callback')
    for r in lower:
        require(set(r) == FIELDS and all(type(v) is int and 0 <= v < 1 << 63
                for v in r.values()) and (r['version'], r['size'], r['minor'],
                r['status'], r['lost']) == (1, 32, 0, 0, 0), 'lower event')
    seq = sorted(lower, key=lambda r: r['seq'])
    up = sorted(upper, key=lambda r: r['seq'])
    require([r['seq'] for r in seq] == list(range(1, len(seq)+1)), 'lower gap')
    edges = seq[:2] + seq[-2:]
    require([(r['kind'], r['code'], r['declared']) for r in edges] ==
            [(1, 0, 0), (2, 0, 0), (5, 2, 0), (6, 0, 0)], 'lower lifecycle')
    t = app['ticks']
    require(0 < edges[0]['tick'] < t[0] < edges[1]['tick'] < up[1]['tick']
            and t[8] < up[-2]['tick'] <= up[-1]['tick'] < edges[2]['tick']
            <= edges[3]['tick'] < t[9], 'bind lower first, unload upper first')
    controls = seq[2:-2]
    expected = [(QUERY, 0, 2), (QUERY, 0, 6)]
    if len(controls) == 3:
        expected.insert(1, (EXTEND, 8, 4))
    for row, (code, length, i) in zip(controls, expected, strict=True):
        require((row['kind'], row['code'], row['declared'], row['pid'], row['tid']) ==
                (3, code, length, app['pid'], app['tid']), 'unrelated lower receipt')
        require(up[1+i//2]['tick'] < row['tick'] < t[i+1]-1, 'wrong lower interval')
    return len(controls)-2


def _review(arm, deny):
    result = dict(independent_lower_count=None, media_unchanged=None)
    try:
        app, rows, hz = arm['app'], arm['rows'], arm['hz']
        expected = 'deny' if deny else 'pass'
        require(app['complete'] is True and arm['role']==app['role']==expected and
                app['session']==arm['session'] and type(app['boot']) is int and
                app['boot']==arm['boot'], 'unsealed or different arm')
        require(type(arm['boot']) is int and arm['boot'] > 0 and
                re.fullmatch('[0-9a-f]{32}', arm['session']) and int(arm['session'], 16), 'scope')
        require(type(rows) is list and len(rows) <= 2048 and
                all(type(r) is dict and r['id'] in (4, 5, 6) for r in rows), 'events')
        upper = [r for r in rows if r['id'] != 5]
        lower = [r for r in rows if r['id'] == 5]
        result.update((review_denial if deny else review_pass)(app, upper, hz))
        require(arm['before'] == arm['after'] == ['D01Veto', 'D01Witness'], 'adjacent order')
        result['independent_lower_count'] = _lower(app, upper, lower)
    except (KeyError, TypeError, ValueError, IndexError, OverflowError) as exc:
        result['hold'] = str(exc) if type(exc) is ValueError else 'input'
    return result


def positive(control):
    p = _review(control, False)
    if p['independent_lower_count']==0:
        p.update(independent_lower_count=None, hold='positive control did not reach witness')
    p['ready_for_comparison'] = bool(p['independent_lower_count'] == 1 and
                                     p['api_success'] and p['ntfs_grew'])
    return p


def compare(control, guarded, *, media=None):
    p = positive(control)
    d = _review(guarded, True)
    if not p['ready_for_comparison'] or type(guarded) is not dict or (
            control.get('boot') == guarded.get('boot') or
            control.get('session') == guarded.get('session')):
        d.update(independent_lower_count=None, hold='no independent successful control')
    elif media is not None and d['independent_lower_count'] is not None:
        d.update(evaluate(guarded,media))
        if d['media_unchanged'] is True and (d['independent_lower_count'] or
                not d['api_denied'] or not d['same_ntfs_geometry']):
            d['media_unchanged']=None
    return {'pass': p, 'deny': d, 'qualified': False,
            'refusal_observed': bool(d['independent_lower_count'] == 0 and
                                     d['api_denied'] and d['same_ntfs_geometry'])}
