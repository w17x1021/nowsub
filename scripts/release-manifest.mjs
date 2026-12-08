import { createHash, createPrivateKey, createPublicKey, sign } from 'node:crypto';
import { createReadStream } from 'node:fs';
import { readFile, stat, writeFile } from 'node:fs/promises';
import { basename } from 'node:path';

const [setup, keyFile, output] = process.argv.slice(2);
if (!output) throw new Error('Usage: node scripts/release-manifest.mjs <setup.exe> <private-key.pem> <version.json>');
const name = basename(setup);
const version = /^NowSub-v((?:0|[1-9][0-9]*)(?:\.(?:0|[1-9][0-9]*)){2})-setup\.exe$/.exec(name)?.[1];
if (!version) throw new Error('Unexpected installer filename');
const url = `https://nowsub-models.magiconch.com/releases/${name}`;
const { size: bytes } = await stat(setup);
if (bytes < 1 || bytes > 512 * 1024 * 1024) throw new Error('Unexpected installer size');
const hash = createHash('sha256');
for await (const chunk of createReadStream(setup)) hash.update(chunk);
const sha256 = hash.digest('hex');
const key = createPrivateKey(await readFile(keyFile));
const expectedKey = (await readFile(new URL('../desktop/native/src/release-public-key.txt', import.meta.url), 'utf8')).trim();
if (key.asymmetricKeyType !== 'ed25519' || createPublicKey(key).export({ format: 'jwk' }).x !== expectedKey) {
  throw new Error('Release signing key does not match the current desktop public key');
}
const message = Buffer.from(`NowSub setup\n${version}\n${bytes}\n${sha256}\n${url}\n`);
const signature = sign(null, message, key).toString('base64url');
await writeFile(output, JSON.stringify({ version, installer: { url, bytes, sha256, signature } }, null, 2) + '\n');
