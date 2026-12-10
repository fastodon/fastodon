// Shared pieces of the browser pass: configuration, the browser, sign-in, the failure recorder and
// the route table.
import { mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { deflateSync } from 'node:zlib';

import { chromium } from 'playwright';
import type { Browser, Page, Route } from 'playwright';

/** A known, explained finding: which step, kind and detail it covers, and why it is right. */
export interface AllowRule {
  step?: RegExp;
  kind?: RegExp;
  detail: RegExp;
  why: string;
}

export interface Failure {
  step: string;
  kind: string;
  detail: string;
  /** The page that linked to the one that failed. */
  from?: string;
  /** A screenshot of the failing step. */
  shot?: string;
}

export interface Allowed {
  step: string;
  kind: string;
  detail: string;
  why: string;
}

export interface Credentials {
  email: string;
  password: string;
}

/** A route from the port's route table, with its path pattern compiled. */
export interface AppRoute {
  spec: string;
  verb: string;
  controller: string;
  action: string | undefined;
  regex: RegExp;
}

/** An RGB colour, each channel 0–255. */
export type Rgb = readonly [number, number, number];

export const ROOT = resolve(dirname(fileURLToPath(import.meta.url)), '..');
export const BASE = (
  process.env.SMOKE_BASE_URL || 'https://localhost:3000'
).replace(/\/$/, '');
export const ORIGIN = new URL(BASE).origin;
export const OUT = resolve(process.env.SMOKE_OUT || join(ROOT, 'tmp/smoke'));
// Names this run's records, so repeated runs never collide and leftovers are easy to spot.
export const RUN = `smoke${Date.now().toString(36)}`;

mkdirSync(join(OUT, 'shots'), { recursive: true });

/** The account to sign in with: SMOKE_EMAIL/SMOKE_PASSWORD, or `Email:`/`Password:` lines in a file. */
export function credentials(): Credentials {
  if (process.env.SMOKE_EMAIL && process.env.SMOKE_PASSWORD) {
    return {
      email: process.env.SMOKE_EMAIL,
      password: process.env.SMOKE_PASSWORD,
    };
  }
  const file =
    process.env.SMOKE_CREDENTIALS || join(ROOT, 'tmp/test-admin.txt');
  const text = readFileSync(file, 'utf8');
  const field = (name: string) =>
    new RegExp(`^${name}:\\s*(.+)$`, 'mi').exec(text)?.[1]?.trim();
  const email = field('Email');
  const password = field('Password');
  if (!email || !password)
    throw new Error(`${file} needs Email: and Password: lines`);
  return { email, password };
}

export async function launch(): Promise<Browser> {
  return chromium.launch({
    channel: process.env.SMOKE_CHANNEL ?? 'chrome',
    headless: !process.env.SMOKE_HEADED,
    // A local server's certificate is usually self-signed. Without this, Chrome refuses the
    // service worker even when the page itself is allowed.
    args: ['--ignore-certificate-errors'],
  });
}

export async function newContext(browser: Browser) {
  return browser.newContext({
    ignoreHTTPSErrors: true,
    viewport: { width: 1280, height: 900 },
    locale: 'en-US',
    acceptDownloads: true,
  });
}

export const url = (path: string) =>
  path.startsWith('http') ? path : `${BASE}${path}`;
export const pathOf = (href: string) => {
  const parsed = new URL(href);
  return parsed.pathname + parsed.search;
};

/** Waits for the page to stop fetching, without failing when it never quite does. */
export async function settle(page: Page, ms = 400) {
  await page
    .waitForLoadState('domcontentloaded', { timeout: 15000 })
    .catch(() => {});
  await page.waitForLoadState('networkidle', { timeout: 8000 }).catch(() => {});
  await page.waitForTimeout(ms);
}

export async function signIn(
  page: Page,
  rec: Recorder,
  { email, password }: Credentials,
) {
  rec.step = 'sign in';
  await page.goto(url('/auth/sign_in'));
  await page.fill('#user_email', email);
  await page.fill('#user_password', password);
  await Promise.all([
    page.waitForNavigation({ timeout: 20000 }).catch(() => {}),
    page.click('form#new_user button[type=submit], form button[type=submit]'),
  ]);
  await settle(page);
  if (new URL(page.url()).pathname.startsWith('/auth/sign_in')) {
    throw new Error('sign-in failed: still on the sign-in page');
  }
}

/**
 * Collects everything that went wrong in the browser, tagged with the step that was running:
 * HTTP errors on any request, failed requests, console errors, uncaught exceptions and
 * Content-Security-Policy violations. Known, explained exceptions go in `allow`.
 */
// Upstream's Rack::Attack allows 300 API requests per token, and as many per address signed out,
// in fixed five-minute windows counted from the epoch. A run makes far more than a person would:
// reads are spread over several tokens (tokens.ts), and steps wait for the next window when a
// token has used this much of the current one.
const THROTTLE_WINDOW = 5 * 60 * 1000;
const THROTTLE_BUDGET = 220;

export class Recorder {
  allow: AllowRule[];
  failures: Failure[] = [];
  allowed: Allowed[] = [];
  step = 'start';
  seen = new Set<string>();
  stepFailures = 0;
  /** The page whose link led to the one being checked, when a crawl knows it. */
  from: string | null = null;
  /** Set while a crawl runs: a 429 then waits for the limit to reset instead of failing. */
  paced = false;
  throttledUntil = 0;
  /** The refusal the form being submitted should end in, when that is the right outcome. */
  expectRefusal?: RegExp | null;
  /** API requests in the current throttle window, by token ('anonymous' when signed out). */
  apiUse = new Map<string, number>();
  apiWindow = 0;
  /** API requests in the whole run, by token, for the summary. */
  apiTotals = new Map<string, number>();
  /** A session's token and the tokens its reads are spread over, by Authorization header. */
  pools = new Map<string, string[]>();
  routed = new WeakSet<object>();

  constructor(allow: AllowRule[] = []) {
    this.allow = allow;
  }

  /** Spreads the reads of the session with this token over it and the extra tokens. */
  share(session: string, extra: string[]) {
    const bearer = (token: string) => `Bearer ${token}`;
    this.pools.set(bearer(session), [session, ...extra].map(bearer));
  }

  /** Counts an API request against its token, moving a session's read to its least used token. */
  async routeApi(route: Route) {
    const request = route.request();
    const headers: Record<string, string> = await request
      .allHeaders()
      .catch(() => ({}));
    const window = Math.floor(Date.now() / THROTTLE_WINDOW);
    if (window !== this.apiWindow) {
      this.apiWindow = window;
      this.apiUse.clear();
    }
    const pool = headers.authorization
      ? this.pools.get(headers.authorization)
      : undefined;
    // Push subscriptions belong to a token, so those stay on the session's.
    const spread =
      pool &&
      request.method() === 'GET' &&
      !new URL(request.url()).pathname.startsWith('/api/v1/push/');
    const use = (token: string) => this.apiUse.get(token) ?? 0;
    const token = spread
      ? pool.reduce((best, t) => (use(t) < use(best) ? t : best))
      : (headers.authorization ?? 'anonymous');
    this.apiUse.set(token, use(token) + 1);
    this.apiTotals.set(token, (this.apiTotals.get(token) ?? 0) + 1);
    if (!spread || token === headers.authorization)
      return route.continue().catch(() => {});
    // Pseudo-headers of HTTP/2 are the browser's to send.
    const forwarded = Object.fromEntries(
      Object.entries(headers).filter(([name]) => !name.startsWith(':')),
    );
    return route
      .continue({ headers: { ...forwarded, authorization: token } })
      .catch(() => {});
  }

  /** How many API requests each token made, in order of use, without the tokens themselves. */
  apiSummary() {
    return [...this.apiTotals.entries()]
      .map(
        ([token, count]) =>
          `${token === 'anonymous' ? 'signed out' : 'token'} ${count}`,
      )
      .join(', ');
  }

  /** Waits for the next throttle window if any token is close to upstream's limit in this one. */
  async pace() {
    const window = Math.floor(Date.now() / THROTTLE_WINDOW);
    if (
      window !== this.apiWindow ||
      Math.max(0, ...this.apiUse.values()) < THROTTLE_BUDGET
    )
      return;
    const wait = (window + 1) * THROTTLE_WINDOW - Date.now() + 1000;
    console.log(
      `    … waiting ${Math.ceil(wait / 1000)}s for the next rate limit window (upstream allows 300 API requests per token in five minutes)`,
    );
    await new Promise((resolve) => setTimeout(resolve, wait));
  }

  /** Forgets what the current step recorded, so a repeat visit is judged on its own. */
  discardStep() {
    for (const failure of this.failures.splice(
      this.failures.length - this.stepFailures,
    )) {
      this.seen.delete(
        `${failure.step}\u0000${failure.kind}\u0000${failure.detail}`,
      );
    }
    this.stepFailures = 0;
  }

  fail(kind: string, detail: string) {
    const rule = this.allow.find(
      (a) =>
        (!a.step || a.step.test(this.step)) &&
        (!a.kind || a.kind.test(kind)) &&
        a.detail.test(detail),
    );
    const key = `${this.step}\u0000${kind}\u0000${detail}`;
    if (this.seen.has(key)) return;
    this.seen.add(key);
    if (rule) {
      this.allowed.push({ step: this.step, kind, detail, why: rule.why });
      return;
    }
    this.failures.push({
      step: this.step,
      kind,
      detail,
      ...(this.from ? { from: this.from } : {}),
    });
    this.stepFailures += 1;
    console.log(`  ✗ [${this.step}] ${kind}: ${detail.slice(0, 400)}`);
  }

  attach(page: Page) {
    const context = page.context();
    if (!this.routed.has(context)) {
      this.routed.add(context);
      void context.route(
        (u) => u.origin === ORIGIN && u.pathname.startsWith('/api/'),
        (route) => this.routeApi(route),
      );
    }
    page.on('console', (message) => {
      if (message.type() !== 'error') return;
      const text = message.text();
      // The response listener already reports these, with the URL.
      if (
        text.startsWith(
          'Failed to load resource: the server responded with a status of',
        )
      )
        return;
      this.fail('console', text);
    });
    page.on('pageerror', (error) =>
      this.fail('exception', (error.stack || String(error)).slice(0, 1500)),
    );
    page.on('response', (response) => {
      const status = response.status();
      const request = response.request();
      if (
        request.isNavigationRequest() &&
        response.frame() === page.mainFrame()
      )
        REACHED.add(pathOrUrl(response.url()));
      if (status < 400) return;
      // A crawler loads pages far faster than a person does and runs into upstream's own
      // throttle (Rack::Attack, 300 requests in 5 minutes per token). The crawl waits for the
      // limit to reset and visits the page again instead of counting this.
      if (status === 429 && this.paced) {
        const reset = Date.parse(response.headers()['x-ratelimit-reset'] ?? '');
        this.throttledUntil = Math.max(
          this.throttledUntil,
          Number.isNaN(reset) ? Date.now() + 60000 : reset,
        );
        return;
      }
      this.fail(
        `http ${status}`,
        `${request.method()} ${pathOrUrl(response.url())}`,
      );
    });
    page.on('requestfailed', (request) => {
      const error = request.failure()?.errorText ?? '';
      // Navigating away cancels whatever was still loading; an error status already reported by
      // the response listener fails the load as well.
      if (
        error === 'net::ERR_ABORTED' ||
        error === 'net::ERR_HTTP_RESPONSE_CODE_FAILURE'
      )
        return;
      this.fail(
        'request failed',
        `${request.method()} ${pathOrUrl(request.url())} ${error}`,
      );
    });
    page.on('dialog', (dialog) => dialog.accept().catch(() => {}));
  }
}

const pathOrUrl = (href: string) => {
  try {
    const parsed = new URL(href);
    return parsed.origin === ORIGIN ? parsed.pathname + parsed.search : href;
  } catch {
    return href;
  }
};

/** Reports any securitypolicyviolation event as a console error, which the recorder catches. */
export const CSP_PROBE = `
  document.addEventListener('securitypolicyviolation', (event) => {
    console.error('CSP violation: ' + event.violatedDirective + ' blocked ' + (event.blockedURI || 'inline') + ' on ' + location.pathname);
  });
`;

/** The routes upstream defines, from the port's generated route table, in Rails' match order. */
export function loadRoutes(): AppRoute[] {
  const source = readFileSync(
    join(ROOT, 'crates/server/src/config/route_table.rs'),
    'utf8',
  );
  const pattern =
    /GeneratedRoute \{ spec: "([^"]*)", verb: "([^"]*)", controller: (?:Some\("([^"]*)"\)|None), action: (?:Some\("([^"]*)"\)|None)/g;
  const routes: AppRoute[] = [];
  for (const [, spec, verb, controller, action] of source.matchAll(pattern)) {
    if (!spec || !verb || !controller) continue;
    routes.push({ spec, verb, controller, action, regex: compile(spec) });
  }
  return routes;
}

function compile(spec: string) {
  let out = '';
  for (let i = 0; i < spec.length; i += 1) {
    const c = spec.charAt(i);
    if (c === '(') out += '(?:';
    else if (c === ')') out += ')?';
    else if (c === ':' || c === '*') {
      const name = /^\w+/.exec(spec.slice(i + 1))?.[0] ?? '';
      i += name.length;
      out += c === '*' ? '.*' : name === 'format' ? '[^/.]+' : '[^/]+?';
    } else out += c.replace(/[.+?^${}|[\]\\]/g, '\\$&');
  }
  return new RegExp(`^${out}$`);
}

/** Every path any pass loaded or fetched, for the never-reached list. */
export const REACHED = new Set<string>();

export function matchRoute(routes: AppRoute[], path: string, verb = 'GET') {
  const pathname = path.split('?', 1)[0] ?? path;
  return routes.find(
    (r) => r.verb.split('|').includes(verb) && r.regex.test(pathname),
  );
}

export const routeName = (route: AppRoute) =>
  `${route.spec.replace('(.:format)', '')} ${route.controller}#${route.action}`;

const CRC_TABLE = Array.from({ length: 256 }, (_, n) => {
  let c = n;
  for (let k = 0; k < 8; k += 1) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
  return c >>> 0;
});

function crc32(bytes: Uint8Array) {
  let c = 0xffffffff;
  for (const byte of bytes) c = (CRC_TABLE[(c ^ byte) & 0xff] ?? 0) ^ (c >>> 8);
  return (c ^ 0xffffffff) >>> 0;
}

function chunk(type: string, data: Buffer) {
  const head = Buffer.alloc(8);
  head.writeUInt32BE(data.length, 0);
  head.write(type, 4, 'ascii');
  const crc = Buffer.alloc(4);
  crc.writeUInt32BE(crc32(Buffer.concat([head.subarray(4), data])), 0);
  return Buffer.concat([head, data, crc]);
}

/**
 * Writes a PNG of `width`×`height` in OUT and returns its path: diagonal bands of `colors`, so
 * images are told apart by their colour and their blurhash differs.
 */
export function png(
  name: string,
  width: number,
  height: number,
  colors: readonly Rgb[],
) {
  const rows: Buffer[] = [];
  for (let y = 0; y < height; y += 1) {
    const row = Buffer.alloc(1 + width * 3);
    for (let x = 0; x < width; x += 1) {
      const [r, g, b] = colors[
        Math.floor((x + y) / Math.max(8, Math.floor(width / 6))) % colors.length
      ] ?? [0, 0, 0];
      row.set([r, g, b], 1 + x * 3);
    }
    rows.push(row);
  }
  const header = Buffer.alloc(13);
  header.writeUInt32BE(width, 0);
  header.writeUInt32BE(height, 4);
  header.set([8, 2, 0, 0, 0], 8);
  const file = join(OUT, name);
  writeFileSync(
    file,
    Buffer.concat([
      Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]),
      chunk('IHDR', header),
      chunk('IDAT', deflateSync(Buffer.concat(rows))),
      chunk('IEND', Buffer.alloc(0)),
    ]),
  );
  return file;
}
