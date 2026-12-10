// The audit pass: the pages people use most, held to more than "it loads". On each it runs axe
// (WCAG 2.1 A and AA) in the light and the dark theme, checks that every image shown loaded, and
// opens it again on a phone, where nothing may run off the side of the screen. Signed out, it
// opens the public pages in Arabic, which must lay out right to left. Every violation is written
// to OUT/audit.json; the serious and critical ones fail the run.
import { readFileSync, writeFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import { join } from 'node:path';

import type { AxeResults, RunOptions } from 'axe-core';
import type { Browser, Page } from 'playwright';

import { go, session } from './app.ts';
import { CSP_PROBE, OUT, settle, url } from './lib.ts';
import type { Recorder } from './lib.ts';

/** The page's window once axe has been injected into it. */
interface AxeWindow {
  axe?: { run(context: Document, options: RunOptions): Promise<AxeResults> };
}

/** One axe violation, with its elements folded into kinds. */
interface Violation {
  id: string;
  impact: string | null;
  help: string;
  targets: { target: string; why: string }[];
}

/** How far a page scrolls sideways, and the first elements that reach past the screen. */
type Overflow = { scroll: number; culprits: string[] } | null;

/** One page view, as audit.json records it. */
interface PageView {
  path: string;
  signedIn?: boolean;
  phone?: boolean;
  locale?: string;
  violations?: Partial<Record<'light' | 'dark', Violation[]>>;
  broken?: string[];
  overflow?: Overflow;
}

/** The gallery's posts, by fixture name, as gallery/fixtures.json keeps them. */
type Fixtures = Partial<Record<string, { id: string }>>;

const AXE = readFileSync(
  createRequire(import.meta.url).resolve('axe-core/axe.min.js'),
  'utf8',
);
const TAGS = ['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa'];
const FAILING = new Set(['serious', 'critical']);
const PHONE = {
  viewport: { width: 390, height: 844 },
  deviceScaleFactor: 2,
  isMobile: true,
  hasTouch: true,
};

function signedInPages(me: { username: string }, fixtures: Fixtures) {
  return [
    '/home',
    '/notifications',
    '/explore',
    '/public/local',
    '/conversations',
    '/bookmarks',
    '/favourites',
    '/lists',
    '/follow_requests',
    `/@${me.username}`,
    ...(fixtures.image ? [`/@${me.username}/${fixtures.image.id}`] : []),
    ...(fixtures.poll ? [`/@${me.username}/${fixtures.poll.id}`] : []),
    '/search',
    '/keyboard-shortcuts',
    '/settings/profile',
    '/settings/preferences/appearance',
    '/filters',
    '/admin/dashboard',
    '/admin/accounts',
  ];
}

// The sign-up form redirects while registrations are closed, and the terms of service exist only
// once an admin publishes them, so neither is a fixed page to audit.
const SIGNED_OUT = [
  '/about',
  '/explore',
  '/public/local',
  '/auth/sign_in',
  '/privacy-policy',
];

/**
 * Runs axe on the page as it is; returns the violations, each with its elements as kinds: React's
 * generated ids, record ids and row positions are folded, so one kind of element is one finding.
 */
async function axe(page: Page): Promise<Violation[]> {
  // Through DevTools rather than a script tag, which the page's CSP rightly refuses.
  if (
    !(await page.evaluate(
      () => typeof (window as Window & AxeWindow).axe === 'object',
    ))
  )
    await page.evaluate(AXE);
  return page.evaluate(async (tags: string[]) => {
    const axe = (window as Window & AxeWindow).axe;
    if (!axe) throw new Error('axe did not load');
    const { violations } = await axe.run(document, {
      runOnly: { type: 'tag', values: tags },
      resultTypes: ['violations'],
    });
    return violations.map((v) => ({
      id: v.id,
      impact: v.impact ?? null,
      help: v.help,
      targets: v.nodes.map((n) => ({
        target: n.target
          .join(' ')
          .replace(/_r_[0-9a-z]+_/g, '_r_*_')
          .replace(/\d{6,}/g, 'N')
          .replace(/:nth-child\(\d+\)/g, ''),
        why: (n.failureSummary ?? '').split('\n').slice(1, 2).join('').trim(),
      })),
    }));
  }, TAGS);
}

/** Images on screen that failed to load. */
async function brokenImages(page: Page): Promise<string[]> {
  return page.evaluate(async () => {
    const images = [...document.querySelectorAll('img')].filter(
      (img) => img.checkVisibility() && img.getAttribute('src'),
    );
    await Promise.all(
      images.map((img) =>
        Promise.race([
          new Promise<void>((done) => {
            if (img.complete) {
              done();
              return;
            }
            img.addEventListener('load', () => done(), { once: true });
            img.addEventListener('error', () => done(), { once: true });
          }),
          new Promise((done) => setTimeout(done, 6000)),
        ]),
      ),
    );
    return images
      .filter((img) => img.complete && !img.naturalWidth)
      .map((img) => img.currentSrc || img.src);
  });
}

/** Elements that reach past the right edge of the screen, and how far the page scrolls sideways. */
async function overflow(page: Page): Promise<Overflow> {
  return page.evaluate(() => {
    const width = document.documentElement.clientWidth;
    const scroll = document.documentElement.scrollWidth - width;
    if (scroll <= 1) return null;
    const culprits: string[] = [];
    for (const el of document.querySelectorAll('body *')) {
      const box = el.getBoundingClientRect();
      if (
        box.width &&
        (box.right > width + 1 || box.left < -1) &&
        el.checkVisibility()
      ) {
        const parentToo =
          el.parentElement &&
          el.parentElement.getBoundingClientRect().right > width + 1;
        if (!parentToo)
          culprits.push(
            `${el.tagName.toLowerCase()}${el.id ? `#${el.id}` : ''}${el.className && typeof el.className === 'string' ? `.${el.className.split(' ').filter(Boolean).slice(0, 2).join('.')}` : ''} (${Math.round(box.left)}–${Math.round(box.right)})`,
          );
      }
      if (culprits.length >= 3) break;
    }
    return { scroll, culprits };
  });
}

/** Switches the theme and waits for the colour transitions it starts, so axe reads the end colours. */
async function setScheme(page: Page, scheme: string) {
  await page.evaluate(
    (s: string) =>
      document.documentElement.setAttribute('data-color-scheme', s),
    scheme,
  );
  await page.evaluate(async () => {
    await new Promise((resolve) => requestAnimationFrame(resolve));
    const finite = document
      .getAnimations()
      .filter((a) => a.effect?.getComputedTiming().endTime !== Infinity);
    await Promise.race([
      Promise.all(finite.map((a) => a.finished.catch(() => {}))),
      new Promise((resolve) => setTimeout(resolve, 3000)),
    ]);
  });
}

// Pages the server renders itself; the rest are the web app's, opened as a click in it would.
const SERVER_PAGE = /^\/(settings|admin|filters|auth|oauth)(\/|$)/;

async function open(page: Page, path: string, signedIn: boolean) {
  if (signedIn && !SERVER_PAGE.test(path)) await go(page, path);
  else {
    await page.goto(url(path));
    await settle(page, 800);
  }
  // Let the column's first content arrive.
  await page
    .locator(
      'article, .empty-column-indicator, form, .account__header, main h1, main h2',
    )
    .first()
    .waitFor({ timeout: 8000 })
    .catch(() => {});
  await settle(page, 300);
}

export async function auditPass(browser: Browser, page: Page, rec: Recorder) {
  console.log('— audit');
  const report: { pages: PageView[] } = { pages: [] };
  const fixtures = ((): Fixtures => {
    try {
      return JSON.parse(
        readFileSync(join(OUT, 'gallery/fixtures.json'), 'utf8'),
      );
    } catch {
      return {};
    }
  })();
  await page.goto(url('/home'));
  await settle(page, 800);
  const me = await session(page);

  const judge = (path: string, where: string, violations: Violation[]) => {
    for (const v of violations) {
      if (v.impact === null || !FAILING.has(v.impact)) continue;
      const kinds = Map.groupBy(
        v.targets,
        ({ target, why }) => `${target} — ${why}`,
      );
      for (const [kind, nodes] of kinds)
        rec.fail(
          'a11y',
          `${where} ${path}: ${v.id} (${v.impact}, ${nodes.length}×) ${kind}`,
        );
    }
  };

  // Desktop, signed in, both themes.
  for (const path of signedInPages(me, fixtures)) {
    rec.step = `audit: ${path}`;
    await rec.pace();
    await open(page, path, true);
    const violations: PageView['violations'] = {};
    const entry: PageView = { path, signedIn: true, violations };
    for (const scheme of ['light', 'dark'] as const) {
      await setScheme(page, scheme);
      const found = await axe(page);
      violations[scheme] = found;
      judge(
        path,
        scheme,
        scheme === 'light'
          ? found
          : found.filter((v) => v.id === 'color-contrast'),
      );
    }
    const broken = await brokenImages(page);
    entry.broken = broken;
    for (const src of broken) rec.fail('image', `${path}: ${src} did not load`);
    report.pages.push(entry);
  }
  await page.evaluate(() =>
    document.documentElement.removeAttribute('data-color-scheme'),
  );

  // A phone, signed in: the same pages must fit the screen.
  const phoneContext = await browser.newContext({
    ...PHONE,
    ignoreHTTPSErrors: true,
    storageState: await page.context().storageState(),
  });
  await phoneContext.addInitScript(CSP_PROBE);
  const phone = await phoneContext.newPage();
  rec.attach(phone);
  await phone.goto(url('/home'));
  await settle(phone, 800);
  for (const path of signedInPages(me, fixtures)) {
    rec.step = `audit: phone ${path}`;
    await rec.pace();
    await open(phone, path, true);
    const wide = await overflow(phone);
    if (wide)
      rec.fail(
        'layout',
        `phone ${path}: the page scrolls ${wide.scroll}px sideways — ${wide.culprits.join(' | ')}`,
      );
    report.pages.push({ path, phone: true, overflow: wide });
  }
  await phoneContext.close();

  // Signed out, in English on a desktop and in Arabic on a phone.
  for (const { locale, options } of [
    { locale: 'en', options: { viewport: { width: 1280, height: 900 } } },
    { locale: 'ar', options: PHONE },
  ]) {
    const context = await browser.newContext({
      ...options,
      locale,
      ignoreHTTPSErrors: true,
    });
    await context.addInitScript(CSP_PROBE);
    const visitor = await context.newPage();
    rec.attach(visitor);
    for (const path of SIGNED_OUT) {
      rec.step = `audit: signed out (${locale}) ${path}`;
      await rec.pace();
      await open(visitor, path, false);
      const entry: PageView = { path, signedIn: false, locale, broken: [] };
      if (locale === 'en') {
        const light = await axe(visitor);
        entry.violations = { light };
        judge(path, 'signed out', light);
      } else {
        const dir = await visitor.evaluate(
          () =>
            document.documentElement.getAttribute('dir') ??
            getComputedStyle(document.body).direction,
        );
        if (dir !== 'rtl')
          rec.fail(
            'rtl',
            `${path} in Arabic is laid out ${dir ?? 'left to right'}, not right to left`,
          );
        const wide = await overflow(visitor);
        entry.overflow = wide;
        if (wide)
          rec.fail(
            'layout',
            `phone (ar) ${path}: the page scrolls ${wide.scroll}px sideways — ${wide.culprits.join(' | ')}`,
          );
      }
      const broken = await brokenImages(visitor);
      entry.broken = broken;
      for (const src of broken)
        rec.fail('image', `${path} (${locale}): ${src} did not load`);
      report.pages.push(entry);
    }
    await context.close();
  }

  writeFileSync(join(OUT, 'audit.json'), JSON.stringify(report, null, 2));
  const all = report.pages.flatMap((p) =>
    Object.values(p.violations ?? {}).flat(),
  );
  const byImpact = all.reduce<Record<string, number>>(
    (acc, v) => ({
      ...acc,
      [String(v.impact)]: (acc[String(v.impact)] ?? 0) + 1,
    }),
    {},
  );
  console.log(
    `  ${report.pages.length} page views; violations by impact ${JSON.stringify(byImpact)} (details in audit.json)`,
  );
  return { views: report.pages.length, byImpact };
}
