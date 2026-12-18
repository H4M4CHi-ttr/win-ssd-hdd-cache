"""Frame a local D01 open window for d01_layout --direct-open.

Run in a private L0 evidence directory, after the outside custody checks.
No devices, arguments, VM commands or trace sessions. Use a binary pipe.
"""
import os
from pathlib import Path
import stat
import struct
import sys

MARK_COUNT = 34
MAX_EVENTS = 240_001
MIB = 1 << 20


def read_local(name, limit):
    path = Path(name)
    info = path.lstat()
    if (not stat.S_ISREG(info.st_mode) or
            getattr(info, 'st_file_attributes', 0) & stat.FILE_ATTRIBUTE_REPARSE_POINT or
            info.st_size > limit):
        raise ValueError('invalid input')
    with path.open('rb') as f:
        data = f.read(limit + 1)
        end = os.fstat(f.fileno())
    if len(data) != info.st_size or end.st_size != len(data) or not os.path.samestat(info, end):
        raise ValueError('changed input')
    return data


def packet():
    names = set(os.listdir('.'))
    actor, = [k for k in ('open.issuer', 'open.incomplete') if k in names]
    if actor == 'open.incomplete' and 'open.final' in names:
        raise ValueError('interruption and success together')
    parts = [
        read_local('collector.stdout.bin', MIB),
        read_local(actor, MARK_COUNT*128),
        read_local('open.events', MAX_EVENTS*128),
        read_local('open.stopped', 128),
        read_local('open.final', 128) if 'open.final' in names else b'',
    ]
    if (len(parts[1]) != MARK_COUNT*128 or len(parts[2]) % 128 or
            len(parts[3]) != 128 or ('open.final' in names and len(parts[4]) != 128)):
        raise ValueError('record shape')
    return [struct.pack('<8s6I', b'D01OP001', *(len(b) for b in parts), 0), *parts]


if __name__ == '__main__':
    try:
        if len(sys.argv) != 1 or sys.stdout.isatty():
            raise ValueError('binary pipe required')
        for data in packet():
            sys.stdout.buffer.write(data)
        sys.stdout.buffer.flush()
    except (OSError, ValueError):
        sys.exit('D01_OPEN_INPUT_HELD')
