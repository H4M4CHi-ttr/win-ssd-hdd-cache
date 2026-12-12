import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { mkdtempSync, rmdirSync, unlinkSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import test from 'node:test';
import { fileURLToPath } from 'node:url';
import { readFixedSelector } from './read-fixed-selector.mjs';

const pe = 0x80;
const optional = pe + 24;
const textHeader = optional + 240;
const recordHeader = textHeader + 40;
const textOffset = 0x200;
const recordOffset = 0x400;
const recordRva = 0x2000;
const code = Buffer.from([0x31, 0xc0, 0xc3]);
const selector = variant => Buffer.from('P04REVIEW\\MODEL_T2\\UNIT_' + variant + '\0', 'utf16le');
const sha256 = bytes => createHash('sha256').update(bytes).digest('hex');

function section(image, header, name, size, rva, rawSize, fileOffset, flags) {
  image.write(name, header, 'ascii');
  for (const [offset, value] of [[8, size], [12, rva], [16, rawSize], [20, fileOffset], [36, flags]]) {
    image.writeUInt32LE(value, header + offset);
  }
}

function fixture(kind = 'host', variant = 'A') {
  const image = Buffer.alloc(0xa00);
  image.write('MZ');
  image.writeUInt32LE(pe, 60);
  image.write('PE', pe);
  image.writeUInt16LE(0x8664, pe + 4);
  image.writeUInt16LE(2, pe + 6);
  image.writeUInt16LE(240, pe + 20);
  image.writeUInt16LE(kind === 'sys' ? 0x1022 : 0x22, pe + 22);
  image.writeUInt16LE(0x20b, optional);
  image.writeUInt32LE(0x1000, optional + 16);
  image.writeUInt32LE(0x1000, optional + 32);
  image.writeUInt32LE(0x200, optional + 36);
  image.writeUInt32LE(0x3000, optional + 56);
  image.writeUInt32LE(0x200, optional + 60);
  image.writeUInt16LE(kind === 'sys' ? 1 : 3, optional + 68);
  image.writeUInt32LE(16, optional + 108);
  section(image, textHeader, '.text', code.length, 0x1000, 0x200, textOffset, 0x60000020);
  section(image, recordHeader, '.p04id', 1032, recordRva, 0x600, recordOffset, 0x40000040);
  code.copy(image, textOffset);
  const payload = selector(variant);
  image.writeUInt32LE(1, recordOffset);
  image.writeUInt32LE(payload.length, recordOffset + 4);
  payload.copy(image, recordOffset + 8);
  return image;
}

function expected(variant) {
  const payload = selector(variant);
  return { recordRva, payloadRva: recordRva + 8, byteCount: payload.length,
    sha256: sha256(payload), textSha256: sha256(code) };
}

test('reads the fixed payload and initialized code independently in EXE and SYS', () => {
  for (const kind of ['host', 'sys']) {
    for (const variant of ['A', 'B']) {
      assert.deepEqual(readFixedSelector(fixture(kind, variant), kind, variant), expected(variant));
    }
  }
});

test('rejects cross-kind, non-AMD64, DLL and a SYS with a certificate table', () => {
  assert.throws(() => readFixedSelector(fixture('host'), 'sys', 'A'));
  assert.throws(() => readFixedSelector(fixture('sys'), 'host', 'A'));
  const image = fixture();
  image.writeUInt16LE(0xaa64, pe + 4);
  assert.throws(() => readFixedSelector(image, 'host', 'A'));
  image.writeUInt16LE(0x8664, pe + 4);
  image.writeUInt16LE(0x2022, pe + 22);
  assert.throws(() => readFixedSelector(image, 'host', 'A'));
  const driver = fixture('sys');
  driver.writeUInt32LE(driver.length, optional + 144);
  driver.writeUInt32LE(8, optional + 148);
  assert.throws(() => readFixedSelector(Buffer.concat([driver, Buffer.alloc(8)]), 'sys', 'A'));
});

test('rejects wrong variant, other identifiers, invalid type, counts and terminators', () => {
  assert.throws(() => readFixedSelector(fixture('host', 'B'), 'host', 'A'));
  assert.throws(() => readFixedSelector(fixture('host', 'C'), 'host', 'C'));
  assert.throws(() => readFixedSelector(fixture('host', 'C'), 'host', 'A'));
  const image = fixture();
  image.writeUInt32LE(2, recordOffset);
  assert.throws(() => readFixedSelector(image, 'host', 'A'));
  image.writeUInt32LE(1, recordOffset);
  for (const count of [0, 2, 51, 1026, selector('A').length + 2]) {
    image.writeUInt32LE(count, recordOffset + 4);
    assert.throws(() => readFixedSelector(image, 'host', 'A'));
  }
  image.writeUInt32LE(selector('A').length, recordOffset + 4);
  for (const [offset, codeUnit] of [[8, 0], [8 + selector('A').length - 2, 65], [1030, 65]]) {
    const malformed = Buffer.from(image);
    malformed.writeUInt16LE(codeUnit, recordOffset + offset);
    assert.throws(() => readFixedSelector(malformed, 'host', 'A'));
  }
});

const malformedSections = {
  'missing .p04id': image => image.write('.other', recordHeader),
  'duplicate .p04id': image => {
    const duplicate = Buffer.concat([image, image.subarray(recordOffset)]);
    duplicate.writeUInt16LE(3, pe + 6);
    duplicate.writeUInt32LE(0x4000, optional + 56);
    section(duplicate, recordHeader + 40, '.p04id', 1032, 0x3000, 0x600, 0xa00, 0x40000040);
    return duplicate;
  },
  'virtual tail taken from file alignment padding': image => image.writeUInt32LE(1024, recordHeader + 8),
  'virtual tail only backed by zero fill': image => image.writeUInt32LE(1024, recordHeader + 16),
  'virtual tail past SizeOfImage': image => image.writeUInt32LE(0x2000, optional + 56),
  'raw tail past EOF': image => image.subarray(0, recordOffset + 1031),
  'raw range aliases PE headers': image => image.writeUInt32LE(0, recordHeader + 20),
  'raw range aliases another section': image => image.writeUInt32LE(0x400, textHeader + 20),
  'RVA aliases another section': image => image.writeUInt32LE(recordRva, textHeader + 12),
  'RVA overlaps the tail of another section': image => image.writeUInt32LE(0x1001, textHeader + 8),
};
for (const [name, mutate] of Object.entries(malformedSections)) {
  test('rejects ' + name, () => {
    const image = fixture();
    const changed = mutate(image);
    assert.throws(() => readFixedSelector(Buffer.isBuffer(changed) ? changed : image, 'host', 'A'));
  });
}

test('requires initialized readable data without writable, executable, or discardable flags', () => {
  for (const flags of [0x40000000, 0x40, 0xc0000040, 0x60000040, 0x42000040, 0x400000c0]) {
    const image = fixture();
    image.writeUInt32LE(flags, recordHeader + 36);
    assert.throws(() => readFixedSelector(image, 'host', 'A'));
  }
});

test('ignores an overlay copy when the actual record is missing or has a different value', () => {
  const good = fixture();
  const decoy = good.subarray(recordOffset);
  const missing = Buffer.from(good);
  missing.write('.other', recordHeader);
  assert.throws(() => readFixedSelector(Buffer.concat([missing, decoy]), 'host', 'A'));
  assert.throws(() => readFixedSelector(Buffer.concat([fixture('host', 'B'), decoy]), 'host', 'A'));
  assert.deepEqual(readFixedSelector(Buffer.concat([good, decoy]), 'host', 'A'), expected('A'));
});

test('CLI returns only metadata and rejects wrong or unrestricted targets', () => {
  const directory = mkdtempSync(join(tmpdir(), 'p04-fixed-pe-'));
  const imagePath = join(directory, 'fixture.exe');
  const script = fileURLToPath(new URL('./read-fixed-selector.mjs', import.meta.url));
  try {
    writeFileSync(imagePath, fixture());
    const run = (kind, variant) => spawnSync(process.execPath, [script, imagePath, kind, variant], { encoding: 'utf8' });
    const valid = run('host', 'A');
    assert.equal(valid.status, 0, valid.stderr);
    assert.equal(valid.stderr, '');
    assert.deepEqual(JSON.parse(valid.stdout), expected('A'));
    for (const variant of ['B', 'UNRESTRICTED']) {
      const invalid = run('host', variant);
      assert.notEqual(invalid.status, 0);
      assert.equal(invalid.stdout, '');
      assert.doesNotMatch(invalid.stderr, /P04REVIEW|UNRESTRICTED|fixture\.exe/);
    }
  } finally {
    unlinkSync(imagePath);
    rmdirSync(directory);
  }
});
