import * as fs from 'node:fs';

const [pieces, scaleFile, tableFile, tokenizer, out] = process.argv.slice(2);
const names = fs.readFileSync(pieces, 'utf8').split('\n');
const scale = fs.readFileSync(scaleFile);
const table = fs.readFileSync(tableFile);
if (scale.length !== names.length * 4 || table.length !== names.length * 512) throw new Error('크기가 맞지 않는다');
const have = new Set(names);
const bare = Object.keys(JSON.parse(fs.readFileSync(tokenizer, 'utf8')).model.vocab)
  .filter((t) => /^(##)?[a-z0-9]+$/.test(t) && !have.has(t));
const byBytes = (a, b) => Buffer.compare(Buffer.from(a), Buffer.from(b));
const order = names.map((_, i) => i).sort((a, b) => byBytes(names[a], names[b]));
bare.sort(byBytes);
const u32 = (n) => { const b = Buffer.alloc(4); b.writeUInt32LE(n); return b; };
const section = (list) => {
  const offsets = Buffer.alloc((list.length + 1) * 4);
  let at = 0;
  list.forEach((t, i) => { offsets.writeUInt32LE(at, i * 4); at += Buffer.byteLength(t); });
  offsets.writeUInt32LE(at, list.length * 4);
  return [offsets, Buffer.from(list.join(''))];
};
const longest = [...names, ...bare].reduce((m, t) => Math.max(m, [...t.replace(/^##/, '')].length), 0);
fs.writeFileSync(out, Buffer.concat([
  Buffer.from('DNMT'), u32(1), u32(names.length), u32(bare.length), u32(longest),
  ...section(order.map((i) => names[i])),
  ...section(bare),
  ...order.map((i) => scale.subarray(i * 4, i * 4 + 4)),
  ...order.map((i) => table.subarray(i * 512, i * 512 + 512)),
]));
console.log('조각', names.length, '이름만', bare.length, '가장 긴', longest, '바이트', fs.statSync(out).size);
