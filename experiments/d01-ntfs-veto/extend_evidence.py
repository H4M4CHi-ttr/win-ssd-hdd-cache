"""One future NTFS-only extension window. No device access or actuation.

Inputs require an externally verified same-boot, single-instance binding,
trusted decoder, complete ETL, QPC origin, P04 audit and restoration records.
The observed results remain separate even if the application disagrees.
"""
import struct

EXTEND = 0x900F0
QUERY = 0x90064
FIELDS = set('id version size seq tick pid tid minor kind code lost status declared'.split())


def require(condition, why):
    if not condition:
        raise ValueError(why)


def geometry(pair, mib):
    # One fixed VOLUME_DISK_EXTENTS and the basic NTFS_VOLUME_DATA_BUFFER.
    extent, raw = pair
    require(type(extent) is bytes and len(extent) == 32 and
            type(raw) is bytes and len(raw) == 96, 'bounded replies')
    count, disk, start, length = struct.unpack('<I4xI4xqq', extent)
    require((count, disk, start, length) == (1, 1, 1 << 20, mib << 20), 'extent')
    volume, sectors, clusters, sector, cluster = struct.unpack('<Qqq16xII48x', raw)
    require(volume and (sector, cluster) == (512, 4096) and
            0 < sectors <= length // sector and clusters == sectors // 8, 'NTFS data')
    return volume, sectors, clusters


def extension_input(anchor, before):
    # Proposed guest experiment, not a generic resize API. The two extents
    # are the 32 MiB preparation and its independently verified 33 MiB result.
    first = geometry(anchor, 32)
    pre = geometry(before, 33)
    limit = (33 << 20) // 512
    require(first == pre and pre[1] in (65535, 65536) and limit - pre[1] >= 8, 'no verified gap')
    return struct.pack('<q', limit)  # proposed absolute count, never a byte delta


def review_denial(app, rows, qpc_frequency):
    return _upper(app, rows, qpc_frequency, deny=True)


def review_pass(app, rows, qpc_frequency):
    return _upper(app, rows, qpc_frequency, deny=False)


def _upper(app, rows, qpc_frequency, *, deny):
    require(type(app) is dict and type(rows) is list and 7 <= len(rows) <= 1024, 'window')
    expected = extension_input(app['anchor'], app['before'])
    prior, after = geometry(app['before'], 33), geometry(app['after'], 33)
    require(prior[0] == after[0] and app['same_handle'] is True, 'different volume or handle')
    for name in ('calls', 'pid', 'tid', 'error', 'bytes', 'code', 'frequency'):
        require(type(app[name]) is int and 0 <= app[name] < (1 << 32), name)
    require(type(app['success']) is bool and app['calls'] == 1 and app['pid'] and app['tid']
            and type(qpc_frequency) is int and qpc_frequency == app['frequency'] > 0
            and app['code'] == EXTEND and type(app['payload']) is bytes
            and app['payload'] == expected, 'issuer')
    ticks = app['ticks']
    require(len(ticks) == 10 and all(type(t) is int and 0 < t < 1 << 63 for t in ticks)
            and all(a < b for a, b in zip(ticks, ticks[1:])), 'boundaries')
    attach, bound, pre_start, pre_end, enter, leave, read, returned, unloading, end = ticks
    for r in rows:
        require(type(r) is dict and set(r) == FIELDS and
                all(type(x) is int and 0 <= x < 1 << 63 for x in r.values()) and
                (r['id'], r['version'], r['size'], r['lost']) == (4 if deny else 6, 1, 32, 0) and
                r['tick'] > 0 and r['minor'] < 256, 'trace envelope')
    seq = sorted(rows, key=lambda r: r['seq'])
    require([r['seq'] for r in seq] == list(range(1, len(rows)+1)), 'missing or duplicate')
    edges = seq[:2] + seq[-2:]
    require([r['kind'] for r in edges] == [1,2,5,6] and
            all(not (r['minor'] or r['status'] or r['declared']) for r in edges) and
            [r['code'] for r in edges] == [0,0,2,0] and
            edges[0]['tick'] < attach < edges[1]['tick'] < bound and
            unloading < edges[2]['tick'] <= edges[3]['tick'] < end, 'one instance')
    controls = seq[2:-2]
    # Deliberately closed sample. No extra callback, lock or dismount can
    # be silently omitted from the selected history.
    require(len(controls) == 3 and
            [(r['kind'], r['code'], r['status'], r['declared']) for r in controls] ==
            [(3, QUERY, 0, 0), (4 if deny else 3, EXTEND, 0xc0000022 if deny else 0, 8),
             (3, QUERY, 0, 0)], 'control series')
    for r, lo, hi in zip(controls, (pre_start, enter, read), (pre_end, leave, returned), strict=True):
        require((r['minor'],r['pid'],r['tid']) == (0,app['pid'],app['tid']) and
                lo + 1 < r['tick'] < hi - 1, 'thread or clock boundary')
    if not deny:
        return dict(local_pass_sequence=controls[1]['seq'],
                    api_success=app['success'] and app['error'] == app['bytes'] == 0,
                    ntfs_grew=after[1] in (67583, 67584) and after[2] > prior[2],
                    independent_lower_count=None, media_unchanged=None)
    return dict(local_denial_sequence=controls[1]['seq'],
                api_denied=not app['success'] and app['error'] == 5 and app['bytes'] == 0,
                same_ntfs_geometry=prior == after, independent_lower_count=None, media_unchanged=None)
