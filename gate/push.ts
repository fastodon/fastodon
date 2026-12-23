// Web Push test helper.
//   bun push.ts keygen                  -> {"p256dh","auth","priv"} (base64url)
//   bun push.ts decrypt keys.json rec.json -> {"plaintext", "vapid": {...}}
import crypto from 'node:crypto';
import fs from 'node:fs';

const b64u = (b: Buffer) => b.toString('base64url');
const unb64u = (s: string) => Buffer.from(s.replace(/=+$/, ''), 'base64url');
const hmac = (key: Buffer, data: Buffer) =>
  crypto.createHmac('sha256', key).update(data).digest();
const hkdf = (salt: Buffer, ikm: Buffer, info: Buffer, len: number) =>
  Buffer.from(crypto.hkdfSync('sha256', ikm, salt, info, len));
const gcm = (key: Buffer, nonce: Buffer, data: Buffer) => {
  const d = crypto.createDecipheriv('aes-128-gcm', key, nonce);
  d.setAuthTag(data.subarray(data.length - 16));
  return Buffer.concat([
    d.update(data.subarray(0, data.length - 16)),
    d.final(),
  ]);
};

function header(headers: Record<string, string>, name: string) {
  const key = Object.keys(headers).find(
    (k) => k.toLowerCase() === name.toLowerCase(),
  );
  return key ? headers[key] : undefined;
}

function param(value: string | undefined, name: string) {
  const m = (value ?? '').match(new RegExp(`(?:^|[;,\\s])${name}=([^;,\\s]+)`));
  return m ? m[1] : undefined;
}

function vapid(headers: Record<string, string>) {
  const auth = header(headers, 'Authorization') ?? '';
  let jwt: string | undefined, k: string | undefined;
  const m = auth.match(/^vapid\s+t=([^,\s]+),\s*k=([^,\s]+)/i);
  if (m) [jwt, k] = [m[1], m[2]];
  else if (/^WebPush\s+/i.test(auth)) {
    jwt = auth.replace(/^WebPush\s+/i, '');
    k = param(header(headers, 'Crypto-Key'), 'p256ecdsa');
  }
  if (!jwt || !k) return { ok: false, auth };
  const [h, p, s] = jwt.split('.');
  const pub = unb64u(k);
  const key = crypto.createPublicKey({
    key: {
      kty: 'EC',
      crv: 'P-256',
      x: b64u(pub.subarray(1, 33)),
      y: b64u(pub.subarray(33, 65)),
    },
    format: 'jwk',
  });
  const ok = crypto.verify(
    'sha256',
    Buffer.from(`${h}.${p}`),
    { key, dsaEncoding: 'ieee-p1363' },
    unb64u(s),
  );
  return {
    ok,
    k,
    header: JSON.parse(unb64u(h).toString()),
    claims: JSON.parse(unb64u(p).toString()),
  };
}

const [cmd, a, b] = process.argv.slice(2);
if (cmd === 'keygen') {
  const ecdh = crypto.createECDH('prime256v1');
  ecdh.generateKeys();
  console.log(
    JSON.stringify({
      p256dh: b64u(ecdh.getPublicKey()),
      auth: b64u(crypto.randomBytes(16)),
      priv: b64u(ecdh.getPrivateKey()),
    }),
  );
} else if (cmd === 'decrypt') {
  const keys = JSON.parse(fs.readFileSync(a, 'utf8'));
  const rec = JSON.parse(fs.readFileSync(b, 'utf8'));
  const body = Buffer.from(rec.body, 'base64');
  const ecdh = crypto.createECDH('prime256v1');
  ecdh.setPrivateKey(unb64u(keys.priv));
  const uaPublic = ecdh.getPublicKey();
  const authSecret = unb64u(keys.auth);
  const encoding = header(rec.headers, 'Content-Encoding');
  let plaintext: Buffer;
  if (encoding === 'aes128gcm') {
    const salt = body.subarray(0, 16);
    const idlen = body[20];
    const asPublic = body.subarray(21, 21 + idlen);
    const secret = ecdh.computeSecret(asPublic);
    const ikm = hmac(
      hmac(authSecret, secret),
      Buffer.concat([
        Buffer.from('WebPush: info\0'),
        uaPublic,
        asPublic,
        Buffer.from([1]),
      ]),
    );
    const prk = hmac(salt, ikm);
    const cek = hmac(
      prk,
      Buffer.from('Content-Encoding: aes128gcm\0\x01'),
    ).subarray(0, 16);
    const nonce = hmac(
      prk,
      Buffer.from('Content-Encoding: nonce\0\x01'),
    ).subarray(0, 12);
    const padded = gcm(cek, nonce, body.subarray(21 + idlen));
    plaintext = padded.subarray(0, padded.lastIndexOf(2));
  } else {
    const salt = unb64u(param(header(rec.headers, 'Encryption'), 'salt')!);
    const asPublic = unb64u(param(header(rec.headers, 'Crypto-Key'), 'dh')!);
    const secret = ecdh.computeSecret(asPublic);
    const ikm = hkdf(
      authSecret,
      secret,
      Buffer.from('Content-Encoding: auth\0'),
      32,
    );
    const len = (n: number) => Buffer.from([n >> 8, n & 255]);
    const context = Buffer.concat([
      Buffer.from('P-256\0'),
      len(65),
      uaPublic,
      len(65),
      asPublic,
    ]);
    const cek = hkdf(
      salt,
      ikm,
      Buffer.concat([Buffer.from('Content-Encoding: aesgcm\0'), context]),
      16,
    );
    const nonce = hkdf(
      salt,
      ikm,
      Buffer.concat([Buffer.from('Content-Encoding: nonce\0'), context]),
      12,
    );
    const padded = gcm(cek, nonce, body);
    plaintext = padded.subarray(2 + padded.readUInt16BE(0));
  }
  console.log(
    JSON.stringify({
      encoding,
      plaintext: plaintext.toString('utf8'),
      vapid: vapid(rec.headers),
    }),
  );
}
