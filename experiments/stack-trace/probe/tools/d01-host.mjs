// Windows user-mode host fixtures only. The parent verifies package digests
// and signatures. No caller-selectable source, binary, schedule or compiler.
import { spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { mkdtempSync, readFileSync, rmdirSync, unlinkSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const here = fileURLToPath(import.meta.url);
const experiments = path.resolve(path.dirname(here), '../../..');
const veto = [
  '89F5CD2D: 23 registered pre-operations, 19 passes and 4 denials matched',
  'D01 resize: two volume extension passes, no device control registration',
  'D01 teardown: no prior control, neither new offer attached in this load',
  'D01 extension preview: local denial and routing controls matched',
  'D01 volume preview: fast and IRP routing controls matched',
  'D01 checks: startup/unwind, attach isolation, repeated veto, passthrough, loss and bounded teardown passed',
];
const shapes = [
  'data sdk=1', 'disk-start sdk=1', '512-only sdk=1', 'last-block sdk=1', 'past-end sdk=1',
  'two-data sdk=1', 'second-at-end sdk=1', 'no-file sdk=1', 'bypass-rzat sdk=1', 'whole sdk=1',
  'whole-list sdk=0', 'no-range sdk=0', 'short-table sdk=0',
];

function succeeded(row) {
  return row && !row.error && row.signal === null && row.status === 0;
}

export function verifyD01Run(rows) {
  const parent=readFileSync(path.join(experiments,'d01-direct-open/parent-fixture.hex'),'ascii').replaceAll('\r\n','\n');
  if (!/^[0-9a-f]{320}\n$/.test(parent)) throw new Error('D01_PARENT_RECEIPT');
  const control=readFileSync(path.join(experiments,'d01-ntfs-veto/synthetic-control-input.json'),'utf8').replaceAll('\r\n','\n');
  if (JSON.parse(control).length!==7 || !control.endsWith('\n')) throw new Error('D01_CONTROL_SHAPES');
  const owner=readFileSync(path.join(experiments,'stack-trace/host/dsm_owner.txt'),'utf8').replaceAll('\r\n','\n');
  if (createHash('sha256').update(owner).digest('hex')!=='72c2135e191679d9514bd21d43f2eec4cbb7fd69a5c00a838097de92515a5840') {
    throw new Error('D01_OWNER_RECEIPT');
  }
  const expected = [veto.join('\n'), ...Array.from({length:33}, (_,i) => 'ok '+i), shapes.join('\n'),
    'D01_ISSUER_PASS', 'D01_VIEW_VERIFIED',
    'PASS: synthetic partition relations and filter-name visibility',
    'D01 EXTEND: registered pre-op, six extension denials, mount/verify/query pass, both losses held',
    'D01 pass: unprotected extension and loss held',
    'D01 lower: independent passive receipt and loss held', owner.slice(0,-1),
    'D01 DSM range: bounded private projection, no transfer authority',
    ...[4,6,5].map(id=>'D01 unload '+id+': seven edges, failed write marked lost'),
    parent.slice(0,-1),control.slice(0,-1)];
  if (rows.length !== expected.length) throw new Error('D01_HOST_COUNT');
  for (const [i, text] of expected.entries()) {
    const r = rows[i];
    if (!succeeded(r) || r.stderr !== '' || r.stdout?.replaceAll('\r\n','\n') !== text+'\n') {
      throw new Error('D01_HOST_RESULT '+i);
    }
  }
  return 'D01_HOST_PASS veto=6 hold=33 sdk=13 open=2 topology=1 extend=3 owner=7 ranges=1 unload=3 parent=1 control=1';
}

function run(kit) {
  const pins = JSON.parse(readFileSync(path.join(experiments,'rust-wdk/tools/pins.json'),'utf8'));
  const include = path.join(kit,'Include',pins.kitVersion);
  const scratch = mkdtempSync(path.join(tmpdir(),'d01-host-'));
  const generated = [];
  const results = [];
  const digest = p => createHash('sha256').update(readFileSync(p)).digest('hex');
  function invoke(command,args,limit) {
    const r = spawnSync(command,args,{cwd:scratch, encoding:'utf8', timeout:limit,
      windowsHide:true, maxBuffer:4*1024*1024});
    if (!succeeded(r)) {
      process.stderr.write(r.stdout ?? '');
      process.stderr.write(r.stderr ?? '');
      throw new Error('D01_HOST_COMMAND_FAILED '+path.basename(command)+' '+(r.error?.code ?? r.signal ?? r.status));
    }
    return r;
  }
  function compile(name,source,headers) {
    const exe = path.join(scratch,name+'.exe');
    const obj = path.join(scratch,name+'.obj');
    generated.push(exe,obj);
    const input = path.join(experiments,source);
    const cpp=source.endsWith('.cpp');
    const flags = ['/nologo','/MT','/O2','/GS','/W4','/WX','/showIncludes','/utf-8'];
    if(cpp)flags.push('/TP','/std:c++20','/EHsc','/permissive-','/DUNICODE','/D_UNICODE',
      '/D_WIN32_WINNT=0x0A00','/DNTDDI_VERSION=0x0A00000C');
    else flags.push('/TC','/std:c17');
    const role=name.replace(/^unload-/, '');
    if(['extend','pass','witness'].includes(role))flags.push('/DD01_LAB_EXTEND');
    if(role!==name)flags.push('/DD01_LAB_LIFECYCLE');
    if(role==='pass')flags.push('/DD01_LAB_PASS');
    if(role==='witness')flags.push('/DD01_LAB_WITNESS');
    if(name==='control')for(const base of ['include','probe/include','probe/common'])
      flags.push('/I'+path.join(experiments,'stack-trace',base));
    if (!cpp && name !== 'sdk') {
      flags.push('/D_AMD64_', '/DAMD64', '/D_WIN32_WINNT=0x0A00', '/DNTDDI_VERSION=0x0A00000C',
        '/D_CRT_SECURE_NO_WARNINGS','/I'+path.join(include,'km'));
    }
    for (const folder of ['shared','um','ucrt']) flags.push('/I'+path.join(include,folder));
    const libs=name==='topology'?['/link','bcrypt.lib']:[];
    const result = invoke('cl.exe',[...flags,'/Fe:'+exe,'/Fo:'+obj,input,...libs],120000);
    const paths = (result.stdout+'\n'+result.stderr).split(/\r?\n/)
      .filter(line=>/^Note: including file:/.test(line))
      .map(line=>path.resolve(scratch,line.slice('Note: including file:'.length).trim()));
    console.log('D01_HOST_SOURCE '+source+' sha256='+digest(input));
    for (const [base,key] of headers) {
      const required=path.join(base,key);
      if (!paths.some(actual=>path.relative(required,actual)==='')) throw new Error('D01_HOST_HEADER '+key);
      console.log('D01_HOST_INCLUDE '+key+' sha256='+digest(required));
    }
    return exe;
  }
  try {
    const ddi = base => [[include,'km/fltKernel.h'],[experiments,base+'/host_ddi.h'],[experiments,base+'/D01Veto.c']];
    const vetoExe=compile('veto','d01-ntfs-veto/host_test.c',[
      ...ddi('d01-ntfs-veto'),[include,'shared/ntdddisk.h'],[include,'shared/ntddvol.h'],
    ]);
    results.push(invoke(vetoExe,[],10000));
    const holdExe=compile('hold','d01-ntfs-veto/hold-v2/host_test.c',ddi('d01-ntfs-veto/hold-v2'));
    for (let i=0;i<=32;i++) results.push(invoke(holdExe,[String(i)],10000));
    const sdkExe=compile('sdk','stack-trace/host/dsm_trim_sdk.c',[[include,'shared/ntddstor.h']]);
    results.push(invoke(sdkExe,[],10000));
    // Only deterministic in-memory fixtures. No laboratory executable.
    const actorHeaders=['records.hpp','issue.hpp','test-actor.hpp'].map(k=>[experiments,'d01-direct-open/'+k]);
    const actor=compile('actor','d01-direct-open/issue-test.cpp',actorHeaders);
    const view=compile('view','d01-direct-open/view-test.cpp',[
      ...actorHeaders,[experiments,'d01-direct-open/view.hpp'],[include,'shared/evntrace.h'],[include,'um/evntcons.h'],
    ]);
    results.push(invoke(actor,[],10000),invoke(view,[],10000));
    const topology=compile('topology','d01-direct-open/topology-test.cpp',[
      [experiments,'d01-direct-open/records.hpp'],[experiments,'d01-direct-open/issue.hpp'],
      [experiments,'d01-direct-open/topology.cpp'],[experiments,'d01-direct-open/target.hpp'],
      [include,'um/fltUser.h'],[include,'um/setupapi.h'],[include,'um/cfgmgr32.h'],
    ]);
    results.push(invoke(topology,[],10000));
    const extend=compile('extend','d01-ntfs-veto/host_extend_test.c',[
      ...ddi('d01-ntfs-veto'),[include,'shared/ntdddisk.h'],
    ]);
    const owner=compile('owner','stack-trace/host/dsm_owner.c',[
      [include,'km/ntddk.h'],[include,'shared/ntddstor.h'],
    ]);
    results.push(invoke(extend,[],10000));
    for(const role of ['pass','witness']) {
      const check=compile(role,'d01-ntfs-veto/host_extend_pass.c',ddi('d01-ntfs-veto'));
      results.push(invoke(check,[],10000));
    }
    results.push(invoke(owner,[],10000));
    const ranges=compile('ranges','stack-trace/host/test_dsm_range.c',[
      [experiments,'stack-trace/host/dsm_range.c'],[experiments,'stack-trace/host/dsm_range.h'],
      [include,'km/ntddk.h'],[include,'shared/ntddstor.h'],
    ]);
    results.push(invoke(ranges,[],10000));
    for(const role of ['extend','pass','witness']) {
      const check=compile('unload-'+role,'d01-ntfs-veto/host_unload.c',ddi('d01-ntfs-veto'));
      results.push(invoke(check,[],10000));
    }
    const parent=compile('parent','d01-direct-open/parent-window-test.cpp',[
      ...actorHeaders,[experiments,'d01-direct-open/parent-window.hpp'],
    ]);
    results.push(invoke(parent,[],10000));
    const control=compile('control','d01-ntfs-veto/host_control_input.c',[
      [include,'km/ntddk.h'],[include,'shared/ntdddisk.h'],[include,'shared/ntddstor.h'],
      [experiments,'d01-ntfs-veto/control_input.h'],[experiments,'stack-trace/include/p02_snapshot.h'],
      [experiments,'stack-trace/probe/common/recorder.c'],[experiments,'stack-trace/probe/include/p04_recorder.h'],
    ]);
    results.push(invoke(control,[],10000));
    const proof=verifyD01Run(results);
    for (const row of results) process.stdout.write(row.stdout);
    return proof;
  } finally {
    // Only these fresh host outputs can be removed. Never recurse into a supplied directory.
    for (const file of generated) {
      try { unlinkSync(file); } catch (error) { if (error.code!=='ENOENT') throw error; }
    }
    rmdirSync(scratch);
  }
}

if (process.argv[1] && path.relative(here,process.argv[1])==='') {
  const [mode,kit,...extra]=process.argv.slice(2);
  if (process.platform!=='win32' || process.arch!=='x64' || mode!=='--kit' ||
      !kit || !path.isAbsolute(kit) || extra.length) throw new Error('D01_HOST_WINDOWS_X64_KIT_REQUIRED');
  console.log(run(kit));
}
