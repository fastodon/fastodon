// Streaming collector: bun stream.ts <base> <token> <seconds> <out.json> <stream[:param]>...
// One WebSocket (token as Sec-WebSocket-Protocol, like the web app) subscribed to every stream given,
// plus one Server-Sent Events connection to the first stream. Writes every event it saw.
// Prints "ready" once both are connected.
import fs from 'node:fs';

const [base, token, seconds, out, ...streams] = process.argv.slice(2);
const events: any[] = [];
const notes: string[] = [];
let pending = 2;
const connected = () => {
  if (--pending === 0) console.log('ready');
};
const ws = new WebSocket(
  base.replace(/^http/, 'ws') + '/api/v1/streaming',
  token,
);
ws.onopen = () => {
  notes.push('ws open');
  for (const s of streams) {
    const [stream, p] = s.split('=');
    const msg: any = { type: 'subscribe', stream };
    if (stream.startsWith('hashtag')) msg.tag = p;
    if (stream === 'list') msg.list = p;
    ws.send(JSON.stringify(msg));
  }
  connected();
};
ws.onmessage = (m) => {
  const e = JSON.parse(String(m.data));
  events.push({
    via: 'ws',
    stream: e.stream,
    event: e.event,
    payload:
      typeof e.payload === 'string' && /^[{[]/.test(e.payload)
        ? JSON.parse(e.payload)
        : e.payload,
  });
};
ws.onerror = (e: any) => notes.push('ws error ' + (e?.message ?? ''));
ws.onclose = (e) => notes.push(`ws close ${e.code} ${e.reason}`);

const [first, firstParam] = streams[0].split('=');
const ssePath =
  first === 'hashtag'
    ? `/api/v1/streaming/hashtag?tag=${firstParam}`
    : first === 'list'
      ? `/api/v1/streaming/list?list=${firstParam}`
      : `/api/v1/streaming/${first.replace(/:/g, '/')}`;
const abort = new AbortController();
void (async () => {
  try {
    const r = await fetch(base + ssePath, {
      headers: {
        Authorization: 'Bearer ' + token,
        Accept: 'text/event-stream',
      },
      signal: abort.signal,
    });
    notes.push(`sse ${r.status} ${r.headers.get('content-type')}`);
    connected();
    const reader = r.body!.getReader();
    let buf = '';
    for (;;) {
      const { value, done } = await reader.read();
      if (done) break;
      buf += new TextDecoder().decode(value);
      let i;
      while ((i = buf.indexOf('\n\n')) >= 0) {
        const block = buf.slice(0, i);
        buf = buf.slice(i + 2);
        const ev = block.match(/^event: (.*)$/m)?.[1];
        const data = block.match(/^data: (.*)$/m)?.[1];
        if (ev)
          events.push({
            via: 'sse',
            stream: [first],
            event: ev,
            payload: data && /^[{[]/.test(data) ? JSON.parse(data) : data,
          });
        else if (block.startsWith(':')) notes.push('sse heartbeat');
      }
    }
  } catch (e: any) {
    if (e.name !== 'AbortError') notes.push('sse error ' + e.message);
  }
})();

setTimeout(
  () => {
    abort.abort();
    ws.close();
    fs.writeFileSync(out, JSON.stringify({ notes, events }, null, 1));
    process.exit(0);
  },
  Number(seconds) * 1000,
);
