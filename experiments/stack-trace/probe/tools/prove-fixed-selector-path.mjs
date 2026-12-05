// Bounded x64 data-flow check for the Windows P04 build-only artifact.
import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { readFileSync } from 'node:fs';
import { inspectPe } from '../../../rust-wdk/tools/pe-check.mjs';

const requireProof = (condition, message) => {
  if (!condition) throw new Error('P04_FIXED_LINKED_PATH: ' + message);
};
const fail = message => requireProof(false, message);
const hex = n => '0x' + n.toString(16);
function readFunctionRanges(image, imageBase, tableRva, tableSize, locate) {
  requireProof(tableSize > 0 && tableSize % 12 === 0, 'missing x64 function table');
  const table = locate(tableRva, tableSize);
  const readRecord = at => ({
    start: image.readUInt32LE(at),
    end: image.readUInt32LE(at + 4),
    unwind: image.readUInt32LE(at + 8),
  });
  const records = new Map();
  let previousEnd = 0;
  for (let i = 0; i < tableSize; i += 12) {
    const record = readRecord(table + i);
    requireProof(record.start >= previousEnd && record.start < record.end &&
      record.unwind !== 0 && record.unwind % 4 === 0, 'invalid x64 function record');
    records.set(record.start, record);
    previousEnd = record.end;
  }
  const ranges = new Map();
  for (const record of records.values()) {
    const seen = new Set();
    let primary = record;
    for (;;) {
      requireProof(!seen.has(primary.start), 'cyclic chained x64 unwind record');
      seen.add(primary.start);
      const header = locate(primary.unwind, 4);
      const flags = image[header] >> 3;
      if ((flags & 4) === 0) break; // UNW_FLAG_CHAININFO
      const version = image[header] & 7;
      requireProof((flags & 3) === 0 && (version === 1 || version === 2), 'invalid chained x64 unwind header');
      // The 12-byte parent RUNTIME_FUNCTION follows the DWORD-aligned unwind codes.
      const parentAt = primary.unwind + 4 + 2 * ((image[header + 2] + 1) & ~1);
      const parent = readRecord(locate(parentAt, 12));
      primary = records.get(parent.start);
      requireProof(primary && primary.end === parent.end && primary.unwind === parent.unwind,
        'chained x64 unwind parent does not match the function table');
    }
    const root = imageBase + primary.start;
    if (!ranges.has(root)) ranges.set(root, []);
    ranges.get(root).push({ from: imageBase + record.start, to: imageBase + record.end });
  }
  return ranges;
}

function readImage(image) {
  inspectPe(image);
  const pe = image.readUInt32LE(60);
  const opt = pe + 24;
  const u32 = at => image.readUInt32LE(at);
  const u64 = at => image.readBigUInt64LE(at);
  const imageBase = Number(u64(opt + 24));
  requireProof(Number.isSafeInteger(imageBase + u32(opt + 56)), 'unsupported image base');
  const directory = i => [u32(opt + 112 + i * 8), u32(opt + 116 + i * 8)];
  const sections = Array.from({ length: image.readUInt16LE(pe + 6) }, (_, i) => {
    const h = opt + 240 + 40 * i;
    return { rva: u32(h + 12), size: Math.min(u32(h + 8), u32(h + 16)), file: u32(h + 20), flags: u32(h + 36) };
  });
  const locate = (rva, n, executable = false) => {
    const candidates = sections.filter(s => rva >= s.rva && rva + n <= s.rva + s.size &&
      (!executable || (s.flags & 0x20000000)));
    requireProof(candidates.length === 1, 'unmapped RVA ' + hex(rva));
    return candidates[0].file + rva - candidates[0].rva;
  };
  const code = (va, size) => {
    const offset = locate(va - imageBase, size, true);
    return image.subarray(offset, offset + size);
  };
  const [exceptionRva, exceptionSize] = directory(3);
  const ranges = readFunctionRanges(image, imageBase, exceptionRva, exceptionSize, locate);

  const [importRva, importSize] = directory(1);
  const imports = new Map();
  const importString = rva => {
    let result = '';
    for (let i = 0; i < 256; i++) {
      const byte = image[locate(rva + i, 1)];
      if (byte === 0) return result;
      requireProof(byte >= 32 && byte <= 126, 'invalid import name');
      result += String.fromCharCode(byte);
    }
    fail('unterminated import name');
  };
  for (let i = 0; i + 20 <= importSize; i += 20) {
    const h = locate(importRva + i, 20);
    if ([0, 4, 8, 12, 16].every(offset => u32(h + offset) === 0)) break;
    const dll = importString(u32(h + 12)).toLowerCase();
    const iat = u32(h + 16);
    const lookup = u32(h) || iat;
    requireProof(iat !== 0 && lookup !== 0, 'missing import table');
    for (let j = 0; ; j += 8) {
      const entry = u64(locate(lookup + j, 8));
      if (entry === 0n) break;
      requireProof(entry <= 0xffffffffn, 'unexpected ordinal import');
      locate(iat + j, 8);
      const address = imageBase + iat + j;
      requireProof(!imports.has(address), 'duplicate IAT slot');
      imports.set(address, { dll, name: importString(Number(entry) + 2) });
    }
  }
  return { imageBase, entry: imageBase + u32(opt + 16), code, ranges, imports };
}

function mapSymbol(map, name, objectPattern) {
  const rows = map.split(/\r?\n/).map(line => line.trim().split(/\s+/))
    .filter(row => /^[\da-f]{4}:[\da-f]{8}$/i.test(row[0]) && row[1] === name);
  requireProof(rows.length === 1 && /^[0-9a-f]{8,16}$/i.test(rows[0][2]) &&
    objectPattern.test(rows[0].at(-1)), 'missing or ambiguous map symbol ' + name);
  return Number.parseInt(rows[0][2], 16);
}

function parseDisassembly(text) {
  const instructions = new Map();
  for (const line of text.split(/\r?\n/)) {
    const match = /^\s*([0-9a-f]{8,16}):\s+([a-z][a-z0-9]*)\b(?:\s+(.*))?$/i.exec(line);
    if (!match) continue;
    const [, address, mnemonic] = match;
    const at = Number.parseInt(address, 16);
    requireProof(!instructions.has(at), 'duplicate instruction address');
    instructions.set(at, { at, mnemonic: mnemonic.toLowerCase(), line: line.trim() });
  }
  return instructions;
}

function functionCode(artifact, disassembly, first) {
  const ranges = artifact.ranges.get(first);
  requireProof(ranges && disassembly.has(first), 'function start is not in both unwind and disassembly data');
  const instructions = new Map();
  for (const { from, to } of ranges) {
    const chunk = [...disassembly.values()].filter(insn => insn.at >= from && insn.at < to)
      .sort((a, b) => a.at - b.at);
    requireProof(chunk[0]?.at === from, 'unwind range start missing from disassembly');
    chunk.forEach((insn, i) => {
      const next = chunk[i + 1]?.at ?? to;
      requireProof(next - insn.at <= 15, 'instruction boundary gap');
      instructions.set(insn.at, { ...insn, next, bytes: artifact.code(insn.at, next - insn.at) });
    });
  }
  return instructions;
}

function branchTarget(insn) {
  const { bytes, next } = insn;
  if (bytes.length === 5 && [0xe8, 0xe9].includes(bytes[0])) return next + bytes.readInt32LE(1);
  if (bytes.length === 2 && (bytes[0] === 0xeb || (bytes[0] >= 0x70 && bytes[0] <= 0x7f))) {
    return next + bytes.readInt8(1);
  }
  if (bytes.length === 6 && bytes[0] === 0x0f && (bytes[1] & 0xf0) === 0x80) {
    return next + bytes.readInt32LE(2);
  }
  return undefined;
}

function ripAddress(insn) {
  const { bytes, next } = insn;
  if (bytes.length >= 6 && (bytes[bytes.length - 5] & 0xc7) === 0x05) {
    return next + bytes.readInt32LE(bytes.length - 4);
  }
  return undefined;
}

function reachable(instructions, first) {
  const visited = new Set();
  const pending = [first];
  while (pending.length) {
    const at = pending.pop();
    if (visited.has(at)) continue;
    const insn = instructions.get(at);
    requireProof(insn !== undefined, 'branch enters an unknown instruction');
    visited.add(at);
    if (['ret', 'ud2'].includes(insn.mnemonic) || insn.bytes[0] === 0xcc) continue;
    if (/^j/.test(insn.mnemonic)) {
      const target = branchTarget(insn);
      if (instructions.has(target)) pending.push(target);
      if (insn.mnemonic === 'jmp') continue;
      requireProof(instructions.has(target), 'conditional branch leaves function at ' + hex(at) +
        (target === undefined ? ' (unknown target)' : ' -> ' + hex(target)));
    }
    pending.push(insn.next);
  }
  return [...visited].sort((a, b) => a - b).map(at => instructions.get(at));
}

function verifyPath(artifact, disassembly, addresses, equal) {
  const { gsEntry, driverEntry, addDevice, matcher, record, payload } = addresses;
  const flow = first => reachable(functionCode(artifact, disassembly, first), first);
  const unique = (hits, description) => {
    requireProof(hits.length === 1, 'missing or ambiguous ' + description);
    return hits[0];
  };
  const entryInstructions = flow(gsEntry);
  const driverInstructions = flow(driverEntry);
  const addInstructions = flow(addDevice);
  const matcherInstructions = flow(matcher);
  const entryTransfer = unique(entryInstructions.filter(insn =>
    ['call', 'jmp'].includes(insn.mnemonic) && branchTarget(insn) === driverEntry), 'transfer to DriverEntry');
  const addAddress = unique(driverInstructions.filter(insn =>
    insn.mnemonic === 'lea' && ripAddress(insn) === addDevice), 'P04AddDevice address in DriverEntry');
  const matcherCall = unique(addInstructions.filter(insn =>
    insn.mnemonic === 'call' && branchTarget(insn) === matcher), 'P04AddDevice call to P04MatchLabSelector');
  const equalCall = unique(matcherInstructions.filter(insn => insn.mnemonic === 'call' &&
    insn.bytes.length === 6 && insn.bytes[0] === 0xff && insn.bytes[1] === 0x15 &&
    ripAddress(insn) === equal), 'P04MatchLabSelector call through RtlEqualUnicodeString IAT');
  const selectorAddresses = matcherInstructions.filter(insn =>
    insn.mnemonic === 'lea' && [record, payload].includes(ripAddress(insn)));
  requireProof(selectorAddresses.length > 0, 'no selector address in matcher');

  const show = insn => ({ instruction: insn.line, bytes: insn.bytes.toString('hex') });
  const callIndex = addInstructions.indexOf(matcherCall);
  return {
    verifiedTransfers: {
      gsToDriverEntry: show(entryTransfer),
      addDeviceToMatcher: show(matcherCall),
      matcherToRtlEqualUnicodeString: show(equalCall),
    },
    addressReferences: {
      addDevice: show(addAddress),
      selector: selectorAddresses.map(show),
    },
    manualReview: {
      status: 'required',
      registration: 'Follow RCX (DriverObject) through the DriverExtension pointer at +0x30. Confirm the P04AddDevice address is stored at AddDevice (+8 within the extension).',
      comparison: 'Follow selector payload VA (record +8) to the stored UNICODE_STRING.Buffer. Confirm the RDX argument at the IAT call points to that descriptor, so [RDX+8] contains the payload VA.',
    },
    instructionEvidence: {
      gsEntry: entryInstructions.map(show),
      driverEntry: driverInstructions.map(show),
      addDeviceCallContext: addInstructions.slice(Math.max(0, callIndex - 5), callIndex + 6).map(show),
      matcher: matcherInstructions.map(show),
    },
  };
}

function prove(image, map, disassemblyText, readback) {
  const artifact = readImage(image);
  const driverObject = /^fixed-driver\.obj$/i;
  const record = mapSymbol(map, 'P04LabSelector', /^fixed-fixed_selector\.obj$/i);
  requireProof(Number.isSafeInteger(readback.recordRva) && artifact.imageBase + readback.recordRva === record &&
    readback.payloadRva === readback.recordRva + 8, 'map and independent selector readback disagree');
  const addresses = {
    gsEntry: mapSymbol(map, 'GsDriverEntry', /^BufferOverflowK:/i),
    driverEntry: mapSymbol(map, 'DriverEntry', driverObject),
    addDevice: mapSymbol(map, 'P04AddDevice', driverObject),
    matcher: mapSymbol(map, 'P04MatchLabSelector', driverObject),
    record,
    payload: artifact.imageBase + readback.payloadRva,
  };
  requireProof(addresses.gsEntry === artifact.entry, 'PE entry is not GsDriverEntry');
  const registryImports = [...artifact.imports.values()].filter(({ name }) =>
    /^(?:Nt|Zw)(?:OpenKey(?:Ex)?|QueryValueKey|Close)$/i.test(name));
  const equalImports = [...artifact.imports.entries()].filter(([, { dll, name }]) =>
    dll === 'ntoskrnl.exe' && name === 'RtlEqualUnicodeString');
  requireProof(equalImports.length === 1, 'RtlEqualUnicodeString import missing or ambiguous');
  const [[equal]] = equalImports;
  return {
    schema: 'p04-fixed-linked-selector-path-v1',
    imageSha256: createHash('sha256').update(image).digest('hex'),
    rva: Object.fromEntries(Object.entries({ ...addresses, rtlEqualIat: equal })
      .map(([name, va]) => [name, hex(va - artifact.imageBase)])),
    addDeviceUnwindRanges: artifact.ranges.get(addresses.addDevice)?.map(({ from, to }) =>
      ({ startRva: hex(from - artifact.imageBase), endRvaExclusive: hex(to - artifact.imageBase) })),
    registryApisInFinalImportTable: registryImports,
    registryImportScope: 'Whole image. Wdmsec may use registry APIs for class security overrides. Fixed probe object references are checked separately during the build.',
    ...verifyPath(artifact, parseDisassembly(disassemblyText), addresses, equal),
  };
}

function selfTest() {
  const functions = [
    [0x100, [['e9fb000000', 'jmp 200h']]],
    [0x200, [
      ['488b4130', 'mov rax,qword ptr [rcx+30h]'],
      ['488d15f5000000', 'lea rdx,[300h]'],
      ['48895008', 'mov qword ptr [rax+8],rdx'],
      ['c3', 'ret'],
    ]],
    [0x300, [['791e', 'jns 320h'], ['c3', 'ret']]],
    [0x310, [['e8eb000000', 'call 400h'], ['c3', 'ret']]],
    [0x320, [['ebee', 'jmp 310h']]],
    [0x400, [
      ['4883ec38', 'sub rsp,38h'],
      ['488d05fd010000', 'lea rax,[608h]'],
      ['4889442428', 'mov qword ptr [rsp+28h],rax'],
      ['488d542420', 'lea rdx,[rsp+20h]'],
      ['ff15e5020000', 'call qword ptr [700h]'],
      ['4883c438', 'add rsp,38h'],
      ['c3', 'ret'],
    ]],
  ];
  const run = (change = (_at, bytes, asm) => [bytes, asm], unwindControl) => {
    const machine = Buffer.alloc(0x900);
    const disassembly = [];
    const table = 0x780;
    function writeRecord(at, fields) {
      fields.forEach((value, i) => machine.writeUInt32LE(value, at + 4 * i));
    }
    const records = functions.map(([first, instructions], index) => {
      let at = first;
      for (const [bytes, asm] of instructions) {
        const [modifiedBytes, modifiedAsm] = change(at, bytes, asm);
        const data = Buffer.from(modifiedBytes, 'hex');
        data.copy(machine, at);
        disassembly.push(at.toString(16).padStart(16, '0') + ': ' + modifiedAsm);
        at += data.length;
      }
      const unwind = 0x800 + 0x20 * index;
      machine[unwind] = 1;
      const record = [first, at, unwind];
      writeRecord(table + 12 * index, record);
      return record;
    });
    // Model the split MSVC emitted: conditional transfer to another unwind
    // range owned by AddDevice. Include a nested chain and an odd code count.
    const primary = records[2];
    const firstChain = records[3];
    const secondChain = records[4];
    machine[firstChain[2]] = (4 << 3) | 1;
    machine[firstChain[2] + 2] = 1;
    writeRecord(firstChain[2] + 8, primary);
    machine[secondChain[2]] = unwindControl === 'foreign' ? 1 : (4 << 3) | 1;
    writeRecord(secondChain[2] + 4, unwindControl === 'cycle' ? secondChain : firstChain);
    if (unwindControl === 'wrong-parent') machine.writeUInt32LE(primary[1] + 1, firstChain[2] + 12);
    const ranges = readFunctionRanges(machine, 0, table, 12 * records.length, (rva, size) => {
      assert.ok(rva + size <= machine.length);
      return rva;
    });
    const artifact = { code: (at, size) => machine.subarray(at, at + size), ranges };
    return verifyPath(artifact, parseDisassembly(disassembly.join('\n')),
      { gsEntry: 0x100, driverEntry: 0x200, addDevice: 0x300, matcher: 0x400, record: 0x600, payload: 0x608 }, 0x700);
  };
  assert.match(run().verifiedTransfers.addDeviceToMatcher.instruction, /call 400h$/);
  for (const [replace, bytes, asm] of [
    [0x100, 'e9fc000000', 'jmp 201h'],
    [0x204, '488d15f6000000', 'lea rdx,[301h]'],
    [0x310, 'e8ec000000', 'call 401h'],
    [0x404, '488d05fc010000', 'lea rax,[607h]'],
    [0x415, 'ff15e6020000', 'call qword ptr [701h]'],
  ]) {
    assert.throws(() => run((at, oldBytes, oldAsm) => at === replace ? [bytes, asm] : [oldBytes, oldAsm]),
      /P04_FIXED_LINKED_PATH/);
  }
  assert.throws(() => run(undefined, 'foreign'), /conditional branch leaves function/);
  assert.throws(() => run(undefined, 'cycle'), /cyclic chained x64 unwind record/);
  assert.throws(() => run(undefined, 'wrong-parent'), /parent does not match the function table/);
  console.log('P04_FIXED_LINKED_PATH_SELF_TEST passed=9');
}

const args = process.argv.slice(2);
if (args.length === 1 && args[0] === '--self-test') {
  selfTest();
} else {
  requireProof(args.length === 4, 'usage: <image.sys> <link.map> <dumpbin.txt> <selector-readback.json>');
  const [image, map, disassembly, readback] = args.map(file => readFileSync(file));
  const receipt = prove(image, map.toString('utf8'), disassembly.toString('utf8'),
    JSON.parse(readback.toString('utf8')));
  receipt.evidenceSha256 = Object.fromEntries(Object.entries({ map, disassembly, readback })
    .map(([name, bytes]) => [name, createHash('sha256').update(bytes).digest('hex')]));
  console.log(JSON.stringify(receipt, null, 2));
}
