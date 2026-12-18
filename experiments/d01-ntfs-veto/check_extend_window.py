"""Windows host check. The guest transport is excluded at compile time."""
from pathlib import Path
import hashlib
import json
import os
import subprocess
import sys
import tempfile

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
from extend_pair import compare, receipt
from test_extend_pair import fixture, trace


def check(ok):
    if not ok:
        raise RuntimeError('D01 extension simulation failed')


def invoke(exe, role):
    r = subprocess.run([str(exe), role], cwd=exe.parent, capture_output=True, timeout=10)
    check(r.returncode == 0 and not r.stderr)
    if role not in ('pass', 'deny'):
        check(r.stdout.decode('ascii').splitlines() == ['HELD '+role])
        return None
    raw,before,after = r.stdout.splitlines()
    row = json.loads(raw)
    # C# supplies the actual app envelope. Only the trace and external binding
    # are synthetic here. Ticks 100 through 1000 are defined by the fake clock.
    arm = fixture(role == 'deny')
    ticks = [40,150,350,550,750,925,940] + [30,130,360,560,760,960,980]
    if role == 'deny':
        del ticks[10]
    for entry, tick in zip(arm['rows'], ticks, strict=True):
        entry['tick'] = tick
    wire = trace(arm['rows']).replace(b'"frequency": 10000000',
                                    b'"frequency": '+str(row['frequency']).encode())
    context = dict(before=json.loads(before), after=json.loads(after), boot=51+(role=='deny'), role=role,
                   session=('d' if role=='deny' else 'a')*32,
                   app_sha256=hashlib.sha256(raw).hexdigest(),
                   projection_sha256=hashlib.sha256(wire).hexdigest())
    return receipt(raw, wire, context)


def main():
    check(sys.platform == 'win32' and len(sys.argv) == 1)
    csc = Path(os.environ['SystemRoot'])/'Microsoft.NET/Framework64/v4.0.30319/csc.exe'
    with tempfile.TemporaryDirectory(prefix='d01-extend-') as tmp:
        exe = Path(tmp)/'ExtendTrialTest.exe'
        build = subprocess.run([str(csc), '/nologo', '/target:exe', '/platform:x64',
                                '/warnaserror+', '/optimize+', '/define:D01_EXTEND_FAKE',
                                '/reference:System.Web.Extensions.dll', '/out:'+str(exe),
                                *[str(HERE/f) for f in ('ExtendWindow.cs','ExtendInstances.cs','ExtendTrialTest.cs')]],
                               cwd=tmp, capture_output=True, timeout=60)
        if build.returncode:
            sys.stderr.buffer.write(build.stdout+build.stderr)
            raise RuntimeError("Mock compiler failed")
        result = compare(invoke(exe, 'pass'), invoke(exe, 'deny'))
        check(result['refusal_observed'] and not result['qualified']
              and result['deny']['media_unchanged'] is None)
        for fault in ('gap','identity','badpost','disks','early','geometry','mode','short',
                      'stackchanged','otherframe','middle','truncated','duplicate','remote','wrongalt'):
            invoke(exe, fault)
        # Separate executable. This build excludes the native token sampler.
        token = Path(tmp)/'UnloadTokenTest.exe'
        build = subprocess.run([str(csc), '/nologo', '/warnaserror+', '/platform:x64',
                                '/define:D01_TOKEN_TEST', '/out:'+str(token),
                                str(HERE/'UnloadTokenTest.cs'), str(HERE/'UnloadToken.cs')],
                               cwd=tmp, capture_output=True, timeout=60)
        if build.returncode:
            sys.stderr.buffer.write(build.stdout+build.stderr)
            raise RuntimeError("Synthetic token compiler failed")
        receipt_token = subprocess.run([str(token)], cwd=tmp, capture_output=True, timeout=10)
        check(receipt_token.returncode == 0 and not receipt_token.stderr and
              receipt_token.stdout.splitlines() ==
              [b'D01 token: synthetic buffers and no-token fallback only'])
    print('D01_EXTEND_SYNTHETIC_ONLY pass=1 deny=1 faults=15 token=1')


if __name__ == '__main__':
    main()
