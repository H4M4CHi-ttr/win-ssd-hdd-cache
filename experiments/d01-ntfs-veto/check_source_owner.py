"""Bounded Win32 IOCP source-owner experiment. No guest or driver."""
from pathlib import Path
import subprocess
import sys
import tempfile

HERE = Path(__file__).resolve().parent
CASES = ('withdraw', 'packet-first', 'producer-first', 'cancel', 'warm')
RECEIPT = HERE / 'source_owner.txt'


def check(condition, reason):
    if not condition:
        raise RuntimeError(reason)


def expected(case):
    waiting = 'probe 0 0 0 0'
    pending = ['pending 997', 'empty 258']
    blocked = ['stop', waiting]
    returned = ['packet 0 4096']
    retired = ['producer']
    if case == 'withdraw':
        middle = blocked + ['unsent', waiting] + retired
    elif case == 'packet-first':
        middle = pending + blocked + returned + [waiting] + retired
    elif case == 'producer-first':
        middle = pending + blocked + retired + [waiting] + returned
    elif case == 'cancel':
        middle = pending + blocked + retired + [waiting, 'cancel-request', waiting, 'packet 995 0']
    elif case == 'warm':
        middle = pending + retired + [waiting] + returned
    elif case == 'late-cancel':
        middle = pending + blocked + ['owner-lost', 'event', 'not-found 1168', waiting]
        middle += returned + [waiting] + retired
    else:
        raise ValueError('case')
    if case == 'warm':
        last = ['probe 1 1 0 0', 'end 1 1 4096']
    elif case in ('cancel', 'late-cancel'):
        last = ['probe 1 0 0 0', 'end 1 1 0']
    else:
        last = ['probe 1 0 1 0', 'claim', 'probe 1 0 0 0',
                'lower', 'probe 1 0 0 1', 'end 0 0 0' if case == 'withdraw' else 'end 1 1 0']
    return '\n'.join(['case ' + case, 'reserve 1 9'] + middle + last) + '\n'


def run():
    late = sys.argv[1:] == ['--late-cancel']
    check(sys.platform == 'win32' and (late or not sys.argv[1:]), 'Windows x64 with its SDK required')
    rows = []
    with tempfile.TemporaryDirectory(prefix='d01-source-') as folder:
        exe = Path(folder) / 'source_owner.exe'
        build = subprocess.run(['cl.exe', '/nologo', '/std:c17', '/utf-8', '/O2', '/MT', '/W4',
                                '/WX', '/D_WIN32_WINNT=0x0A00', '/Fe:source_owner.exe',
                                str(HERE / 'source_owner.c'), '/link', 'bcrypt.lib'],
                               cwd=folder, capture_output=True, timeout=60)
        if build.returncode:
            sys.stderr.buffer.write(build.stdout + build.stderr)
            raise RuntimeError("SDK build failed")
        for case in (('late-cancel',) if late else CASES):
            proc = subprocess.run([str(exe), case], cwd=folder, capture_output=True, timeout=15)
            text = proc.stdout.decode('ascii').replace('\r\n', '\n')
            print(text, end='', flush=True)
            check(proc.returncode == 0 and not proc.stderr, (case, proc.returncode, proc.stderr[:160]))
            check(text == expected(case), ('unexpected source history', case))
            rows.append(text)
    if not late:
        check(''.join(rows) == RECEIPT.read_text(encoding='ascii'), 'different from the retained receipt')


if __name__ == '__main__':
    run()
