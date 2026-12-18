"""End-to-end test for the Windows x64 D01 projection. No ETL or guest.

Use a new private work directory. The test runs only the SDK fixture binary,
packet.py and d01_layout. No real addresses, device names or driver sessions.
"""
import json
import struct
import subprocess
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
READ = HERE.parents[1]/'tests/fixtures/capture-probe-v1/read-pair.hex'


def check(value, message):
    if not value:
        raise AssertionError(message)


def archive():
    # Reuse the legacy native v1 envelope, not a JSON approximation.
    source = bytes.fromhex(READ.read_text(encoding='ascii'))
    records = bytearray(24*96)
    for i, major in enumerate([0, 14, 18, 2]*3):
        off = i * 192
        struct.pack_into('<QQI4xI', records, off, i*2, i+1, 1, major)
        struct.pack_into('<QQI', records, off+96, i*2+1, i+1, 2)
        if major == 14:
            struct.pack_into('<I4xI', records, off+36, 1, 0x2d1080)
        elif major == 18:
            struct.pack_into('<I', records, off+96+64, 0xc0000010)
    out = bytearray(source[:208])
    for call, start, count in [(2, 0, 16), (3, 16, 8), (4, 24, 0)]:
        h = bytearray(source[208:352] if count else source[544:688])
        struct.pack_into('<I', h, 16, 144 + count*96)
        struct.pack_into('<I', h, 24, count)
        for offset, value in [(48, call), (80, start+count), (96, start+count)]:
            struct.pack_into('<Q', h, offset, value)
        out += h + records[start*96:(start+count)*96]
    footer = bytearray(source[688:])
    struct.pack_into('<II', footer, 16, 4, 24)
    struct.pack_into('<I', footer, 28, 3)
    return out + footer


def execute(cmd, root, code, data=b''):
    result = subprocess.run(cmd, cwd=root, input=data, capture_output=True, timeout=12, check=False)
    check(result.returncode == code, (Path(cmd[0]).name, result.returncode, result.stderr[:180]))
    return result.stdout


def main(build, reader, tmp):
    root = Path(tmp).resolve()
    root.mkdir()
    sdk = Path(build).resolve() / 'view-test.exe'
    reader = Path(reader).resolve()
    check(reader.name == 'd01_layout.exe', 'use the offline reader')
    pack = [sys.executable, '-I', '-B', str(HERE / 'packet.py')]
    execute([sdk, '--project-synthetic'], root, 0)
    native = archive()
    with (root / 'collector.stdout.bin').open('xb') as f:
        f.write(native)
    data = execute(pack, root, 0)
    actor = (root/'open.issuer').read_bytes()
    brief = json.loads(execute([reader, '--open-issuer'], root, 4, actor))
    check(brief['completed_routes'] == 3 and brief['position'] == 'unknown', 'issuer only')
    analyzed = json.loads(execute([reader, '--direct-open'], root, 4, data))
    check(analyzed['stop_receipt']['version'] == 1, 'retained v1 layout')
    # Pair the real retired shape (zero flags) with an independent live
    # sample. The historical v1 reply must still fail with those flags.
    changed = bytearray(data)
    start = len(changed) - 2 * 128
    flags, cap, mode = struct.unpack_from('<3Q', changed, start + 56)
    struct.pack_into('<Q', changed, start + 56, 0)
    execute([reader, '--direct-open'], root, 2, changed)
    struct.pack_into('<Q', changed, start + 8, 2)
    execute([reader, '--direct-open'], root, 2, changed)
    struct.pack_into('<4Q', changed, start + 96, flags, cap, mode, 1)
    v2 = json.loads(execute([reader, '--direct-open'], root, 4, changed))
    check(v2.pop('stop_receipt') == {'version': 2, 'query_flags': flags, 'stop_flags': 0},
          'unverified stop reply')
    check(v2 == {k: v for k, v in analyzed.items() if k != 'stop_receipt'},
          'stop format affected route assignment')
    check(analyzed['projection'] == 'ordered_dispatch', analyzed.get('projection'))
    check(analyzed['native_pairs'] == 12 and not analyzed['product_qualified'], 'P04 archive')
    check(analyzed['native_assignment'] == 'sequence_compatible_only', 'no independent cross-key')
    check(len(analyzed['routes']) == 3 and not analyzed['effects_settled'], 'underdetermined')
    for i, route in enumerate(analyzed['routes']):
        check(route['duplicated'] == (i == 1) and route['cleanup_and_close'], 'distinct lifetimes')
        for side in ('create', 'query'):
            check(route[side]['entries'] == ['partmgr', 'p04_dispatch', 'classpnp'], 'receiver order')
            check(route[side]['position'] == 'observed_after_another_call', 'first dispatch')
        check(route['first_effect'] == 'unknown', 'premature effect inference')
    # Loss, other stop owner or a missing trailing byte must be rejected.
    for pos in (-3*128+40, -2*128+80, 32+len(native)+32):
        altered = bytearray(data)
        altered[pos] ^= 1
        execute([reader, '--direct-open'], root, 2, altered)
    execute([reader, '--direct-open'], root, 2, data[:-1])
    with (root/'open.incomplete').open('xb') as f:
        f.write(actor)
    execute(pack, root, 1)
    print('ORDERED_SYNTHETIC_ONLY actor/SDK/packet/P04/reader, negative seals held')


if __name__ == '__main__':
    main(*sys.argv[1:])
