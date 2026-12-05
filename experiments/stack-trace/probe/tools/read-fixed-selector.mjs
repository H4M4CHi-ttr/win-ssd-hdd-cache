// Static read-back for the two synthetic P04 selectors in linked Windows images.
import { createHash } from 'node:crypto';
import { closeSync, fstatSync, openSync, readSync } from 'node:fs';
import { pathToFileURL } from 'node:url';

const MAX_IMAGE_BYTES = 64 * 1024 * 1024;
const RECORD_HEADER_BYTES = 8;
const TEXT_BYTES = 1024;
const RECORD_BYTES = RECORD_HEADER_BYTES + TEXT_BYTES;
const SELECTORS = {
  A: Buffer.from('P04REVIEW\\MODEL_T2\\UNIT_A\0', 'utf16le'),
  B: Buffer.from('P04REVIEW\\MODEL_T2\\UNIT_B\0', 'utf16le'),
};
const MEM_READ = 0x40000000;
const MEM_WRITE = 0x80000000;
const MEM_EXECUTE = 0x20000000;
const MEM_DISCARDABLE = 0x02000000;
const CNT_CODE = 0x20;
const CNT_INITIALIZED_DATA = 0x40;
const CNT_UNINITIALIZED_DATA = 0x80;

class SelectorError extends Error {
  constructor(reason) {
    super('P04_FIXED_SELECTOR_' + reason);
  }
}

const align = (value, alignment) => Math.ceil(value / alignment) * alignment;
const overlaps = (aStart, aEnd, bStart, bEnd) => aStart < bEnd && bStart < aEnd;
const sha256 = bytes => createHash('sha256').update(bytes).digest('hex');

export function readFixedSelector(image, kind, variant) {
  if ((kind !== 'host' && kind !== 'sys') || (variant !== 'A' && variant !== 'B')) {
    throw new SelectorError('USAGE');
  }

  // Follow the bounded PE32+ header reads in experiments/rust-wdk/tools/pe-check.mjs.
  const need = (offset, length) => {
    if (offset < 0 || offset > image.length || length > image.length - offset) {
      throw new SelectorError('BOUNDS');
    }
  };
  const u16 = offset => { need(offset, 2); return image.readUInt16LE(offset); };
  const u32 = offset => { need(offset, 4); return image.readUInt32LE(offset); };
  if (!Buffer.isBuffer(image) || image.length > MAX_IMAGE_BYTES) {
    throw new SelectorError('BOUNDS');
  }
  need(0, 64);
  const pe = u32(60);
  need(pe, 24);
  if (u16(0) !== 0x5a4d || pe < 64 || u32(pe) !== 0x4550 || u16(pe + 4) !== 0x8664) {
    throw new SelectorError('PE');
  }

  const count = u16(pe + 6);
  const optionalSize = u16(pe + 20);
  const characteristics = u16(pe + 22);
  const optional = pe + 24;
  if (count < 1 || count > 96 || optionalSize !== 240 ||
      !(characteristics & 0x0002) || (characteristics & 0x2000)) {
    throw new SelectorError('PE');
  }
  const table = optional + optionalSize;
  const tableEnd = table + count * 40;
  need(optional, tableEnd - optional);
  if (u16(optional) !== 0x20b || u32(optional + 108) !== 16) {
    throw new SelectorError('PE');
  }
  const subsystem = u16(optional + 68);
  if (kind === 'sys') {
    // A zero Certificate Table is an image-header check only.
    if (subsystem !== 1 || u32(optional + 144) !== 0 || u32(optional + 148) !== 0) {
      throw new SelectorError('KIND');
    }
  } else if ((subsystem !== 2 && subsystem !== 3) || (characteristics & 0x1000)) {
    throw new SelectorError('KIND');
  }

  const sectionAlignment = u32(optional + 32);
  const fileAlignment = u32(optional + 36);
  const imageSize = u32(optional + 56);
  const headersSize = u32(optional + 60);
  if (sectionAlignment !== 4096 || fileAlignment < 512 || fileAlignment > sectionAlignment ||
      (fileAlignment & (fileAlignment - 1)) || headersSize < tableEnd ||
      headersSize % fileAlignment !== 0 || imageSize % sectionAlignment !== 0 ||
      align(headersSize, sectionAlignment) > imageSize) {
    throw new SelectorError('LAYOUT');
  }
  need(0, headersSize);

  const sections = [];
  for (let i = 0; i < count; i++) {
    const header = table + i * 40;
    const name = image.toString('latin1', header, header + 8);
    const virtualSize = u32(header + 8);
    const rva = u32(header + 12);
    const rawSize = u32(header + 16);
    const fileOffset = u32(header + 20);
    const flags = u32(header + 36);
    const rvaEnd = rva + align(Math.max(virtualSize, rawSize), sectionAlignment);
    const fileEnd = fileOffset + rawSize;
    if (rva < align(headersSize, sectionAlignment) || rva % sectionAlignment !== 0 || rvaEnd > imageSize) {
      throw new SelectorError('LAYOUT');
    }
    if (rawSize !== 0) {
      if (fileOffset < headersSize || fileOffset % fileAlignment !== 0 || rawSize % fileAlignment !== 0) {
        throw new SelectorError('LAYOUT');
      }
      need(fileOffset, rawSize);
    }
    for (const previous of sections) {
      if ((rva < rvaEnd && previous.rva < previous.rvaEnd &&
          overlaps(rva, rvaEnd, previous.rva, previous.rvaEnd)) ||
          (rawSize !== 0 && previous.rawSize !== 0 &&
          overlaps(fileOffset, fileEnd, previous.fileOffset, previous.fileEnd))) {
        throw new SelectorError('OVERLAP');
      }
    }
    const endOfName = name.indexOf('\0');
    if (endOfName !== -1 && /[^\0]/.test(name.slice(endOfName))) {
      throw new SelectorError('LAYOUT');
    }
    sections.push({ name: endOfName === -1 ? name : name.slice(0, endOfName),
      virtualSize, rva, rawSize, fileOffset, flags, rvaEnd, fileEnd });
  }

  const records = sections.filter(section => section.name === '.p04id');
  if (records.length !== 1) throw new SelectorError('SECTION');
  const record = records[0];
  if (record.virtualSize !== RECORD_BYTES || record.rawSize < RECORD_BYTES) {
    throw new SelectorError('BOUNDS');
  }
  const required = MEM_READ | CNT_INITIALIZED_DATA;
  const prohibited = MEM_WRITE | MEM_EXECUTE | MEM_DISCARDABLE | CNT_CODE | CNT_UNINITIALIZED_DATA;
  if ((record.flags & required) !== required || (record.flags & prohibited)) {
    throw new SelectorError('FLAGS');
  }

  const recordRva = record.rva;
  const byteCount = u32(record.fileOffset + 4);
  if (u32(record.fileOffset) !== 1 || byteCount < 4 || byteCount > TEXT_BYTES || byteCount % 2 !== 0) {
    throw new SelectorError('RECORD');
  }
  const start = record.fileOffset + RECORD_HEADER_BYTES;
  const payload = image.subarray(start, start + byteCount);
  if (payload.readUInt16LE(byteCount - 2) !== 0 ||
      image.subarray(start + byteCount, start + TEXT_BYTES).some(byte => byte !== 0)) {
    throw new SelectorError('RECORD');
  }
  for (let offset = 0; offset < byteCount - 2; offset += 2) {
    if (payload.readUInt16LE(offset) === 0) throw new SelectorError('RECORD');
  }
  if (!payload.equals(SELECTORS[variant])) throw new SelectorError('VALUE');

  const code = sections.filter(section => section.name === '.text');
  if (code.length !== 1) throw new SelectorError('CODE');
  const text = code[0];
  const codeFlags = MEM_READ | MEM_EXECUTE | CNT_CODE;
  if (text.virtualSize === 0 || text.virtualSize > text.rawSize ||
      (text.flags & codeFlags) !== codeFlags || (text.flags & (MEM_WRITE | MEM_DISCARDABLE))) {
    throw new SelectorError('CODE');
  }
  const entry = u32(optional + 16);
  if (!sections.some(section => (section.flags & MEM_EXECUTE) &&
      entry >= section.rva && entry - section.rva < Math.min(section.virtualSize, section.rawSize))) {
    throw new SelectorError('PE');
  }
  const codeBytes = image.subarray(text.fileOffset, text.fileOffset + text.virtualSize);
  return { recordRva, payloadRva: recordRva + RECORD_HEADER_BYTES,
    byteCount, sha256: sha256(payload), textSha256: sha256(codeBytes) };
}

function readImage(path) {
  const fd = openSync(path, 'r');
  try {
    const stats = fstatSync(fd);
    const { size } = stats;
    if (!stats.isFile() || size > MAX_IMAGE_BYTES) throw new SelectorError('BOUNDS');
    const image = Buffer.alloc(size);
    let offset = 0;
    while (offset < size) {
      const count = readSync(fd, image, offset, size - offset, offset);
      if (count === 0) throw new SelectorError('IO');
      offset += count;
    }
    if (fstatSync(fd).size !== size) throw new SelectorError('IO');
    return image;
  } finally {
    closeSync(fd);
  }
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  try {
    if (process.argv.length !== 5) throw new SelectorError('USAGE');
    const [path, kind, variant] = process.argv.slice(2);
    console.log(JSON.stringify(readFixedSelector(readImage(path), kind, variant)));
  } catch (error) {
    console.error(error instanceof SelectorError ? error.message : 'P04_FIXED_SELECTOR_IO');
    process.exitCode = 1;
  }
}
