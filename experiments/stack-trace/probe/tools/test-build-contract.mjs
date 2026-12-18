import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { requiredCases, verifySuite } from './suite-proof.mjs';
const tools = path.dirname(fileURLToPath(import.meta.url));
const repo = path.resolve(tools, '../../../..');
const read = name => readFileSync(path.join(repo,name),'utf8');
const workflow = () => JSON.parse(read('.github/workflows/probe-build-proof.yml'));
const build = () => read('experiments/stack-trace/probe/tools/build.ps1');
const output = (suite,names) => names.map(n=>'P04_CASE_PASS '+n).join('\n')+`\nP04_SUITE_PASS suite=${suite} cases=${names.length}\n`;

test('all three suites require their independently named fixed schedules',()=>{
  assert.equal(requiredCases.wire.length,7); assert.equal(requiredCases.recorder.length,15); assert.equal(requiredCases.driver.length,52);
  for(const [suite,names] of Object.entries(requiredCases)) assert.equal(verifySuite(suite,output(suite,names)),names.length);
});
test('a self-consistent smaller suite cannot omit a mandatory case',()=>{
  for(const [suite,names] of Object.entries(requiredCases)) for(let i=0;i<names.length;i++) assert.throws(()=>verifySuite(suite,output(suite,names.filter((_,j)=>j!==i))));
});
test('zero duplicate mismatched summary and unknown suite are rejected',()=>{
  assert.throws(()=>verifySuite('wire',output('wire',[])));
  assert.throws(()=>verifySuite('wire',output('wire',[...requiredCases.wire,requiredCases.wire[0]])));
  assert.throws(()=>verifySuite('wire',output('wire',requiredCases.wire)+'P04_SUITE_PASS suite=wire cases=7\n'));
  assert.throws(()=>verifySuite('wire',output('recorder',requiredCases.wire)));
  assert.throws(()=>verifySuite('other',output('other',['x'])));
});
test('an additional distinct regression is accepted without weakening minimums',()=>{
  assert.equal(verifySuite('wire',output('wire',[...requiredCases.wire,'extra_regression'])),8);
});
test('workflow uses only least-privilege ordinary hosted jobs',()=>{
  const w=workflow(); assert.deepEqual(w.permissions,{contents:'read'});
  assert.deepEqual(Object.keys(w.jobs).sort(),['host-linux','wdk-source-proof']);
  assert.equal(w.jobs['host-linux']['runs-on'],'ubuntu-24.04');
  assert.equal(w.jobs['wdk-source-proof']['runs-on'],'windows-2022');
  assert.deepEqual(Object.keys(w.on).sort(),['pull_request','push']);
  assert.deepEqual(w.on.push.branches,['main']);
  for(const j of Object.values(w.jobs)) { assert.ok(j['timeout-minutes']>0 && j['timeout-minutes']<=35); assert.equal(j.permissions,undefined); }
});
test('both event filters include the direct Rust scalar-decoder dependency',()=>{
  const w=workflow();
  for(const event of ['pull_request','push']) assert.ok(w.on[event].paths.includes('crates/cache-capture-core/**'));
});
test('D01 runs only the named offline checks, with evidence of nonempty execution',()=>{
  const w=workflow();
  for(const event of ['pull_request','push']) {
    assert.ok(w.on[event].paths.includes('experiments/d01-ntfs-veto/**'));
    assert.ok(w.on[event].paths.includes('experiments/d01-direct-open/**'));
  }
  const step = (job,name) => {
    const found=w.jobs[job].steps.filter(s=>s.name===name);
    assert.equal(found.length,1);
    assert.deepEqual(Object.keys(found[0]).sort(),['name','run']);
    return found[0].run;
  };
  const linux=step('host-linux','D01 offline receipt tests');
  assert.match(linux,/^set -euo pipefail\n/);
  assert.ok(linux.includes('for suite in d01-ntfs-veto/test_pending d01-ntfs-veto/test_hold_evidence '+
    'd01-ntfs-veto/test_extend_evidence d01-ntfs-veto/test_extend_pair d01-ntfs-veto/test_extend_media d01-ntfs-veto/test_extend_bundle '+
    'd01-ntfs-veto/test_extend_history d01-ntfs-veto/test_extend_overlap d01-ntfs-veto/test_unload_lifetime d01-ntfs-veto/test_bypass_query stack-trace/probe/tools/test_disk_model_scope; do'));
  assert.match(linux,/python3 -I -B "experiments\/\$suite\.py"/);
  assert.ok(linux.includes('Ran [1-9][0-9]* tests?'));
  assert.doesNotMatch(linux,/--query|--flush|--two|\|\|/);
  const images=step('wdk-source-proof','D01 synthetic extension image receipts');
  for (const token of ['test-image.ps1','paired lower observer ok','paired upper veto ok',
    'duplicate lower load ok','no lower load ok','wrong lower path ok','D01_IMAGE_RECEIPT_MISSING']) {
    assert.ok(images.includes(token), token);
  }
  assert.doesNotMatch(images,/Start-Process|Get-VM|pnputil|FilterAttach|fltmc|sc\.exe/i);
  const ext=step('wdk-source-proof','D01 synthetic extension issuer');
  assert.ok(ext.includes('check_extend_window.py'));
  assert.ok(ext.includes('D01_EXTEND_SYNTHETIC_ONLY'));
  assert.doesNotMatch(ext,/D01_EXTEND_GUEST|Invoke-Command|Start-Process|Get-Disk/i);
  const stage=read('experiments/d01-ntfs-veto/check_extend_window.py');
  assert.ok(ext.includes('faults=15 token=1'));
  for(const name of ['/define:D01_TOKEN_TEST','UnloadTokenTest.cs','UnloadToken.cs','token=1'])
    assert.ok(stage.includes(name),name);
  assert.doesNotMatch(stage,/D01_GUEST_TOKEN|fltmc/i);
  assert.match(stage,/\/define:D01_EXTEND_FAKE/);
  assert.doesNotMatch(stage,/D01_EXTEND_GUEST|PowerShell|cmd\.exe|shell=True/i);
  const pair=step('wdk-source-proof','D01 synthetic pair inventory');
  for(const marker of ['PAIR_INVENTORY_SYNTHETIC_ONLY','PAIR_TRIAGE_SYNTHETIC_ONLY','PAIR_SCOPE_SYNTHETIC_ONLY',
    'D01_PAIR_TEST_MISSING','D01_PAIR_TEST_RESULT','test-pair-inventory.ps1']) assert.ok(pair.includes(marker),marker);
  assert.doesNotMatch(pair,/Get-Disk|Get-PhysicalDisk|Export-D01PairInventory|Get-CimInstance/i);
  const fixture=read('experiments/stack-trace/tools/test-pair-inventory.ps1');
  assert.doesNotMatch(fixture,/^\. \$source/m);
  const windows=step('wdk-source-proof','D01 synthetic stack order');
  assert.ok(windows.includes('test-lab-stack.ps1'));
  const receipt=step('wdk-source-proof','P04 synthetic BEGIN receipt');
  assert.ok(receipt.includes('test-begin-receipt.ps1'));
  assert.ok(receipt.includes('P04_BEGIN_RECEIPT_PASS'));
  assert.ok(windows.includes('P04_STACK_ORDER_PASS cases=[1-9][0-9]*'));
  assert.doesNotMatch(windows,/Invoke-Command|Start-Process|Get-PnpDevice/i);
  assert.match(build(),/experiments\/d01-ntfs-veto\/test_flush_claim\.c/);
  assert.match(build(),/D01_FLUSH_CLAIM_PASS/);
  assert.doesNotMatch(build(),/\bpending\.c|check_pending\.py|--query-new-temp-file/);
  const stub=read('experiments/d01-ntfs-veto/test_flush_claim.c');
  assert.match(stub,/#define FlushFileBuffers stub_flush/);
  assert.match(stub,/#include "flush_claim\.h"/);
  assert.doesNotMatch(stub,/pending\.c|CreateFile|WriteFile|DeviceIoControl/);
});

test('only pinned checkout and text JSON evidence upload actions are used',()=>{
  const w=workflow(); let uploads=0;
  for(const j of Object.values(w.jobs)) for(const s of j.steps) if(s.uses) {
    if(s.uses==='actions/checkout@3d3c42e5aac5ba805825da76410c181273ba90b1') assert.equal(s.with['persist-credentials'],false);
    else { assert.equal(s.uses,'actions/upload-artifact@ea165f8d65b6e75b540449e92b4886f43607fa02'); uploads++;
      assert.equal(s.with.path,'experiments/stack-trace/probe/out/evidence/*.txt\nexperiments/stack-trace/probe/out/evidence/*.json');
      assert.equal(s.with['if-no-files-found'],'error'); assert.equal(s.with['retention-days'],14); }
  }
  assert.equal(uploads,1);
});
test('workflow has no live device invocation or credential-bearing feature',()=>{
  const text=JSON.stringify(workflow());
  assert.doesNotMatch(text,/self-hosted|pull_request_target|secrets\.|environment"|continue-on-error|always\(\).*collect/);
  assert.doesNotMatch(text,/cache-probe-collector[^\n]*collect --|pnputil|testsigning|bcdedit|sc\.exe/);
  assert.match(text,/test-host\.mjs --suite all/); assert.match(text,/test-build-contract\.mjs/);
});
test('kernel build refuses a non-Actions or non-Windows host',()=>{
  assert.match(build(),/\$env:GITHUB_ACTIONS -ne 'true' -or \$env:RUNNER_OS -ne 'Windows'/);
  assert.match(build(),/P04_BUILD_REQUIRES_EPHEMERAL_WINDOWS_ACTIONS_RUNNER/);
  assert.match(build(),/P04_CHECKOUT_SHA_MISMATCH/);
});
test('same actual driver and snapshot TUs feed host and WDK evidence',()=>{
  const runs=workflow().jobs['host-linux'].steps.flatMap(s=>(s.run ?? '').split('\n'));
  for (const suite of ['all','top']) {
    assert.ok(runs.includes('node experiments/stack-trace/probe/tools/test-host.mjs --suite '+suite));
  }
  const b=build(); for(const s of ['wdk/driver.c','common/wire.c','common/recorder.c','../wdk/upper_snapshot.c']) assert.ok(b.includes("'"+s+"'"));
  assert.match(b,/P04_HOST_WDK_SOURCE_MISMATCH/);
  assert.match(read('experiments/stack-trace/probe/host/driver_schedules.c'),/#include "\.\.\/wdk\/driver\.c"/);
  assert.doesNotMatch(read('experiments/stack-trace/probe/wdk/driver.c'),/#\s*(if|ifdef|elif)[^\n]*(HOST|FAKE|TEST)/);
});
test('only exact kit and two public include directories are accepted',()=>{
  const p=read('experiments/stack-trace/probe/tools/header-paths.ps1');
  assert.match(p,/\$KitRoot/); assert.match(p,/\$SnapshotIncludeRoot/); assert.match(p,/\$ProbeIncludeRoot/);
  assert.match(p,/GetFullPath\(\$ReportedPath, \$CompilerBase\)/);
  assert.doesNotMatch(p,/Root = \$CompilerBase/);
  assert.match(build(),/Resolve-P04KernelHeader/);
  assert.match(read('experiments/stack-trace/probe/tools/test-header-paths.ps1'),/host\\fake-wdk\\ntddk.h/);
});
test('package digest signatures collision and compiler evidence are mandatory',()=>{
  const b=build(); for(const phrase of ['pins.json',"'nuget' @('verify', '-All'",'DOWNLOAD_DIGEST_MISMATCH','KIT_COLLISION','clSha256','linkSha256','libraries','sourceHashes','headerCount']) assert.ok(b.includes(phrase),phrase);
  assert.doesNotMatch(b,/LLVM-.*exe|Start-Process|Install-Module/);
});
test('kernel link retains GS native W^X flags and original PE checker',()=>{
  const b=build(); for(const flag of ["'/kernel'","'/GS'","'/Zl'","'/W4'","'/WX'","'/ENTRY:GsDriverEntry'","'/NXCOMPAT'","'/DYNAMICBASE'","'/INTEGRITYCHECK'","'/NODEFAULTLIB'","'Wdmsec.lib'","'BufferOverflowK.lib'"]) assert.ok(b.includes(flag),flag);
  assert.match(b,/rust-wdk\/tools\/pe-check\.mjs/); assert.match(b,/D09 PE precheck: 22 nonzero cases passed/);
});
test('evidence never promotes build execution into runtime qualification',()=>{
  const b=build(); for(const key of ['driverInstalledOrLoaded','registeredOrAttached','observedLiveRequests','realDeviceAccess','runtimeQualified','windowsClientQualified']) assert.match(b,new RegExp(key+' = \\$false'));
  assert.match(b,/kernelImageLinked = \$true/); assert.match(b,/simulatedDdiScheduling = \$true/);
  assert.doesNotMatch(b,/& \$imagePath|Invoke-Recorded \$imagePath/);
});
test('Windows live feature receives real compilation and link but no invocation',()=>{
  const b=build(); for(const verb of ['check','build']) assert.ok(b.includes(`@('${verb}', '-p', 'cache-probe-collector', '--features', 'experimental-live', '--locked')`));
  assert.doesNotMatch(b,/@\('collect'|cache-probe-collector\.exe/);
});
test('Rust proof rejects zero ignored failed or incomplete summaries',async()=>{
  const {verifyRustProof}=await import('./result-proof.mjs');
  const pass='test example ... ok\ntest result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0s\n';
  assert.equal(verifyRustProof(pass),1);
  for(const bad of ['',pass.replace('1 passed','0 passed'),pass.replace('0 ignored','1 ignored'),pass.replace('0 failed','1 failed'),pass.replace('test result: ok.','test result: FAILED.')]) assert.throws(()=>verifyRustProof(bad));
});
test('Rust proof totals real named passes across targets without deduplicating names',async()=>{
  const {verifyRustProof}=await import('./result-proof.mjs');
  const one='test repeated_name ... ok\ntest result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0s\n';
  const empty='test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0s\n';
  assert.equal(verifyRustProof(one+one+empty),2);
  for(const bad of [empty,one+one.split('\n')[0],one+empty.replace('0 filtered out','1 filtered out'),one.replace('repeated_name ... ok','repeated_name ... ignored'),one.replace('repeated_name ... ok','repeated_name ... FAILED')]) assert.throws(()=>verifyRustProof(bad));
});
test('TAP proof requires complete unique nonzero all-pass summary',async()=>{
  const {verifyTapProof}=await import('./result-proof.mjs');
  const pass='TAP version 13\nok 1 - example\n1..1\n# tests 1\n# suites 0\n# pass 1\n# fail 0\n# cancelled 0\n# skipped 0\n# todo 0\n';
  assert.equal(verifyTapProof(pass),1);
  for(const bad of ['',pass.replace('# pass 1','# pass 0'),pass.replace('# skipped 0','# skipped 1'),pass+'# tests 1\n',pass.replace('# todo 0',''),pass.replace('ok 1 - example','not ok 1 - example')]) assert.throws(()=>verifyTapProof(bad));
});

test('the named user-mode WDK/SDK fixtures run after kit validation and before native linking',()=>{
  const b=build();
  const call="Invoke-Recorded 'node' @('tools/d01-host.mjs', '--kit', $kit) 'd01-host-receipts.txt'";
  const i=b.indexOf(call);
  assert.ok(i>b.indexOf('P04_KIT_COLLISION') && i<b.indexOf('$kernelCompilerArguments ='));
  assert.equal(i,b.lastIndexOf(call));
  assert.match(b,/D01_HOST_PASS veto=6 hold=33 sdk=13 open=2 topology=1 extend=3 owner=7 ranges=1 unload=3 parent=1 control=1/);
  assert.match(b,/throw 'D01_HOST_RECEIPT_MISSING'/);
  const runner=read('experiments/stack-trace/probe/tools/d01-host.mjs');
  for(const source of ['d01-ntfs-veto/host_test.c','d01-ntfs-veto/hold-v2/host_test.c','stack-trace/host/dsm_trim_sdk.c',
    'd01-direct-open/parent-window-test.cpp','d01-direct-open/issue-test.cpp','d01-direct-open/view-test.cpp','d01-direct-open/topology-test.cpp',
    'd01-ntfs-veto/host_unload.c','d01-ntfs-veto/host_control_input.c',
    'd01-ntfs-veto/host_extend_pass.c','d01-ntfs-veto/host_extend_test.c','stack-trace/host/dsm_owner.c','stack-trace/host/test_dsm_range.c']) {
    assert.ok(runner.includes(source), source);
  }
  assert.doesNotMatch(runner,/\.sys\b|\.inf\b|\/kernel\b|pnputil|pending\.c|\.\/collect|CreateFile|DeviceIoControl|shell:\s*true|\/DNDEBUG/i);
  assert.doesNotMatch(runner,/open-guest|one-lab-window|source_owner\.c|--watch|--experimental-live|\.ps1\b|StartTrace|export\.cpp|check_source_owner/);
  assert.ok(runner.includes('/DD01_LAB_EXTEND'));
  for(const role of ['PASS','WITNESS']) assert.ok(runner.includes('/DD01_LAB_'+role));
  assert.doesNotMatch(runner,/--lab-topology|(?:fltlib|setupapi|cfgmgr32)\.lib/i);
  assert.ok(runner.includes('timeout:'));
});

test('D01 receipt requires exact named output for each invocation, including 0 and 32',async()=>{
  const { verifyD01Run } = await import('./d01-host.mjs');
  const ok = stdout => ({status:0,signal:null,stdout,stderr:''});
  const veto = read('experiments/d01-ntfs-veto/host_test.c').matchAll(/^\s+puts\("([^"]+)"\);$/gm);
  const messages = Array.from(veto,m=>m[1]);
  assert.equal(messages.length,6);
  const names = ['data','disk-start','512-only','last-block','past-end','two-data','second-at-end',
    'no-file','bypass-rzat','whole','whole-list','no-range','short-table'];
  const sdk=names.map((n,i)=>n+' sdk='+Number(i<10)).join('\n')+'\n';
  const extension='D01 EXTEND: registered pre-op, six extension denials, mount/verify/query pass, both losses held\n';
  const owner=read('experiments/stack-trace/host/dsm_owner.txt').replaceAll('\r\n','\n');
  const rows=[ok(messages.join('\r\n')+'\r\n'),...Array.from({length:33},(_,i)=>ok('ok '+i+'\n')),ok(sdk),
    ok('D01_ISSUER_PASS\n'),ok('D01_VIEW_VERIFIED\n'),ok('PASS: synthetic partition relations and filter-name visibility\n'),
    ok(extension),ok('D01 pass: unprotected extension and loss held\n'),
    ok('D01 lower: independent passive receipt and loss held\n'),ok(owner),ok('D01 DSM range: bounded private projection, no transfer authority\n'),
    ...[4,6,5].map(id=>ok(`D01 unload ${id}: seven edges, failed write marked lost\n`)),
    ok(read('experiments/d01-direct-open/parent-fixture.hex').replaceAll('\r\n','\n')),
    ok(read('experiments/d01-ntfs-veto/synthetic-control-input.json').replaceAll('\r\n','\n'))];
  assert.equal(verifyD01Run(rows),'D01_HOST_PASS veto=6 hold=33 sdk=13 open=2 topology=1 extend=3 owner=7 ranges=1 unload=3 parent=1 control=1');
  for(let i=0;i<rows.length;i++){
    const one=rows[i], change=to=>rows.map((r,j)=>i===j?to:r);
    assert.throws(()=>verifyD01Run(rows.filter((_,j)=>i!==j)));
    for(const bad of [{stdout:''},{stdout:one.stdout+one.stdout},{stderr:'diagnostic'},
      {error:new Error('timeout')},{status:7},{signal:'SIGTERM'}]){
      assert.throws(()=>verifyD01Run(change({...one,...bad})));
    }
  }
  assert.throws(()=>verifyD01Run([...rows,rows[1]]));
  assert.throws(()=>verifyD01Run(rows.map((r,i)=>i===3?rows[4]:r)));
  assert.throws(()=>verifyD01Run(rows.map(r=>r.stdout===sdk?ok(sdk.replace('past-end sdk=1','past-end sdk=0')):r)));
  assert.throws(()=>verifyD01Run([...rows.slice(0,-2),ok(owner.replace('peer 2','peer 1')),rows.at(-1)]));
  assert.throws(()=>verifyD01Run(rows.map(r=>r.stdout===extension?ok('D01_ISSUER_PASS\n'):r)));
});

test('the optimized D01 replay uses the same receipt on the two existing host jobs',()=>{
  const linux=workflow().jobs['host-linux'].steps.filter(s=>s.name==='D01 optimized admission and stop');
  assert.equal(linux.length,1);
  assert.deepEqual(linux[0].run.split('\n'),[
    'set -euo pipefail',
    'cargo test --release --locked -p cache-model --test replay_contract | tee "$RUNNER_TEMP/d01-replay.txt"',
    `node experiments/stack-trace/probe/tools/result-proof.mjs d01 "$RUNNER_TEMP/d01-replay.txt" | grep -Ex 'P04_RESULT_PROOF kind=d01 passed=[1-9][0-9]*'`
  ]);
  const b=build();
  assert.ok(b.includes("Invoke-Recorded 'cargo' @('test', '--release', '--locked', '-p', 'cache-model', '--test', 'replay_contract') 'd01-replay.txt'"));
  assert.ok(b.includes("Invoke-Recorded 'node' @('tools/result-proof.mjs', 'd01', (Join-Path $evidence 'd01-replay.txt')) 'd01-replay-proof.txt'"));
  assert.ok(b.includes("Get-ResultCount $d01Proof 'd01'"));
});

test('a passing stale replay without a required D01 decision is not evidence for this tree',async()=>{
  const { requiredD01,verifyD01Proof,verifyRustProof }=await import('./result-proof.mjs');
  assert.ok(requiredD01.includes('d01_position::admission::another_owners_equal_revision_is_not_a_fresh_proof'));
  assert.ok(requiredD01.includes('d01_position::compatibility::keeping_an_open_does_not_preserve_the_required_command'));
  assert.ok(requiredD01.includes('d01_position::compatibility::losing_one_alias_cannot_be_hidden_and_a_separate_child_need_not_cost_parent_reads'));
  assert.ok(requiredD01.includes('d01_position::open_observation::a_duplicate_has_its_own_grant_but_not_a_new_create'));
  assert.ok(requiredD01.includes('d01_position::open_observation::an_independent_receiver_can_refute_coverage_without_a_candidate_record'));
  assert.ok(requiredD01.includes('d01_position::open_observation::a_successful_query_cannot_bind_another_partition_or_a_previous_request'));
  assert.ok(requiredD01.includes('d01_position::open_observation::prior_handling_preserves_identity_without_inventing_a_create_access_sample'));
  assert.ok(requiredD01.includes('d01_position::open_observation::both_the_open_and_the_query_must_settle_their_own_effects'));
  assert.ok(requiredD01.includes('d01_stop::windows_source::completed_source_and_returned_send_reference_are_independent'));
  assert.ok(requiredD01.includes('d01_stop::rounds::dsm::owner::only_the_held_incarnation_and_bytes_may_reach_the_model_recipient'));
  assert.ok(requiredD01.includes('d01_stop::rounds::effects::each_sync_requires_its_own_prefix_even_after_a_partial_error'));
  assert.ok(requiredD01.includes('d01_stop::rounds::dsm::a_competing_claim_cannot_turn_a_stale_approval_into_a_transfer'));
  const report=names=>names.map(n=>'test '+n+' ... ok\r\n').join('')+
    'test result: ok. '+names.length+' passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1s\r\n';
  const current=report([...requiredD01,'earlier_contract']);
  assert.equal(verifyD01Proof(current),requiredD01.length);
  for(const entry of requiredD01) {
    const stale=report(requiredD01.filter(n=>n!==entry));
    assert.ok(verifyRustProof(stale)>0);
    assert.throws(()=>verifyD01Proof(stale),/D01_REPLAY_MISSING/);
  }
  for(const bad of [report([...requiredD01,requiredD01[0]]), current.replace('0 filtered','1 filtered'),
    current+report([]),current.replace('... ok','... ignored'),current.replace('... ok','... FAILED')]){
    assert.throws(()=>verifyD01Proof(bad));
  }
});
