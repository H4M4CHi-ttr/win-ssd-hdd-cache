// Runs only the ordinary Windows host EXE with fake DDIs. The SYS is inspected separately.
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

if (process.platform !== 'win32' || process.arch !== 'x64') throw new Error('requires Windows x64 host');
const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const tmp = mkdtempSync(path.join(tmpdir(), 'p04-fixed-host-'));
const flags = ['/nologo','/c','/std:c17','/O2','/GL-','/MT','/W4','/WX','/GS',
  '/D_KERNEL_MODE','/D_AMD64_','/DP04_LAB_FIXED_SELECTOR','/Ihost/fake-wdk','/Ihost','/Iinclude','/I../include'];
function run(exe, args, fail = false) {
  const r = spawnSync(exe, args, {cwd:root, encoding:'utf8', timeout:90000});
  if (r.error || (fail ? r.status === 0 || r.status === null : r.status !== 0)) {
    throw new Error([exe,r.error?.message,r.status,r.stdout,r.stderr].join('\n'));
  }
  return r.stdout.trim();
}
function compile(src, name, extra = []) {
  const obj = path.join(tmp, name + '.obj');
  run('cl.exe', [...flags,...extra,src,'/Fo' + obj]);
  return obj;
}
function inspect(exe, id, reject = false) {
  const s = run(process.execPath, ['tools/read-fixed-selector.mjs',exe,'host',id], reject);
  return reject ? undefined : JSON.parse(s);
}

try {
  const common = [
    compile('wdk/driver.c','driver'),compile('host/fixed_selector_cases.c','host'),
    compile('host/ddi_fake.c','fake',['/DRtlEqualUnicodeString=P04FakeEqual','/DZwOpenKey=P04FakeOpen']),
    compile('host/platform.c','platform'),compile('common/wire.c','wire'),
    compile('common/recorder.c','recorder'),compile('../wdk/upper_snapshot.c','snapshot'),
  ];
  const a = 'P04REVIEW\\MODEL_T2\\UNIT_A';
  const b = a.slice(0,-1) + 'B';
  const validBytes = 2 * (a.length + 1);
  const units = [...a].map(c => c.charCodeAt(0));
  // Replace only the data object. All variants use exactly the same driver and harness objects.
  const controls = [
    ['B',1,validBytes,[...b].map(c=>c.charCodeAt(0))],
    ['bad-type',4,validBytes,units],['empty',1,2,[0]],['odd',1,validBytes-1,units],
    ['oversize',1,1026,units],['internal-nul',1,validBytes,[0,...units.slice(1)]],
    ['unterminated',1,validBytes,[...units,65]],
    ['dirty-tail',1,validBytes,[...units,0,65]],
  ];
  function link(name, data) {
    const exe = path.join(tmp, name+'.exe');
    run('link.exe', ['/NOLOGO','/MACHINE:X64','/INCREMENTAL:NO','/OPT:REF,ICF','/SUBSYSTEM:CONSOLE',
      '/OUT:'+exe, ...common, data]);
    return exe;
  }
  const original = link('fixed-A',compile('wdk/fixed_selector.c','fixed-A'));
  const baseline = inspect(original,'A');
  assert.equal(baseline.byteCount,validBytes);
  inspect(original,'B',true);
  function drive(exe, expected, receipt) {
    const output = run(exe,[String(receipt.payloadRva),String(receipt.byteCount),expected]);
    const valid = expected !== 'invalid';
    assert.equal(output,'P04_FIXED_HOST_OK mode='+expected+' comparisons='+(valid?3:0)+
      ' cases=3 scope_offers='+(valid?9:0)+' scope_attachments='+(valid?3:0));
    return output;
  }
  console.log(drive(original,'A',baseline), JSON.stringify(baseline));
  for (const [name,type,bytes,chars] of controls) {
    const src = path.join(tmp, name+'.c');
    writeFileSync(src,'#include "p04_fixed_selector.h"\n#pragma section(".p04id",read)\n'+
      '__declspec(allocate(".p04id")) const P04FixedSelector P04LabSelector={'+type+'u,'+bytes+
      'u,{'+chars.join(',')+'}};\n');
    const exe = link('control-'+name,compile(src,name));
    if (name==='B') {
      const receipt = inspect(exe,'B');
      assert.match(receipt.textSha256,/^[0-9a-f]{64}$/);
      assert.equal(receipt.textSha256,baseline.textSha256);
      assert.equal(receipt.payloadRva,baseline.payloadRva);
      inspect(exe,'A',true);
      console.log(drive(exe,'B',receipt), JSON.stringify(receipt));
    } else {
      inspect(exe,'A',true);
      console.log(name,drive(exe,'invalid',baseline));
    }
  }
} finally {
  rmSync(tmp,{recursive:true,force:true});
}
