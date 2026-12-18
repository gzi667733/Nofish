// Rebuild the checked-in Windows icon from the vector master with Node and sharp.
const fs = require("node:fs");
const path = require("node:path");
const sharp = require("sharp");

const assets = path.join(__dirname, "../native/nofish-desktop/assets");
const svg = fs.readFileSync(path.join(assets, "Nofish.svg"));
const sizes = [16, 20, 24, 28, 32, 36, 40, 48, 56, 64, 72, 80, 96, 128, 256];

// 32-bit BGRA plus an AND mask for shell controls that still request a DIB.
function dib(size, rgba) {
  const stride = Math.ceil(size / 32) * 4;
  const mask = 40 + rgba.length;
  const b = Buffer.alloc(mask + stride * size);
  b.writeUInt32LE(40, 0);
  b.writeUInt32LE(size, 4);
  b.writeUInt32LE(2 * size, 8);
  b.writeUInt16LE(1, 12);
  b.writeUInt16LE(32, 14);
  b.writeUInt32LE(rgba.length, 20);
  for (let row = 0; row < size; ++row) {
    for (let x = 0; x < size; ++x) {
      const from = 4 * ((size - 1 - row) * size + x);
      const to = 40 + 4 * (row * size + x);
      b[to] = rgba[from + 2];
      b[to + 1] = rgba[from + 1];
      b[to + 2] = rgba[from];
      b[to + 3] = rgba[from + 3];
      if (!b[to + 3]) b[mask + row * stride + (x >> 3)] |= 0x80 >> (x & 7);
    }
  }
  return b;
}

async function build() {
  const directory = Buffer.alloc(6 + 16 * sizes.length);
  directory.writeUInt16LE(1, 2);
  directory.writeUInt16LE(sizes.length, 4);
  const chunks = [directory];
  let offset = directory.length;
  for (const [i, size] of sizes.entries()) {
    const icon = sharp(svg).ensureAlpha().resize(size, size);
    const bytes = size < 64 ? dib(size, await icon.raw().toBuffer())
      : await icon.png({compressionLevel: 9}).toBuffer();
    const pos = 6 + i * 16;
    directory[pos] = directory[pos + 1] = size % 256;
    directory.writeUInt16LE(1, pos + 4);
    directory.writeUInt16LE(32, pos + 6);
    directory.writeUInt32LE(bytes.length, pos + 8);
    directory.writeUInt32LE(offset, pos + 12);
    chunks.push(bytes);
    offset += bytes.length;
  }
  fs.writeFileSync(path.join(assets, "Nofish.ico"), Buffer.concat(chunks));
  await sharp(svg).png({compressionLevel: 9}).toFile(path.join(assets, "NofishBrand.png"));
}

build().catch(e => { console.error(e); process.exitCode = 1; });
