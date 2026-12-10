// The browser pass over a running Fastodon server.
//
//   bun run smoke [forms] [webapp] [interact] [social] [gallery] [audit] [pages] [public]
//
// With no arguments every pass runs. It signs in with SMOKE_EMAIL/SMOKE_PASSWORD, or with the
// `Email:`/`Password:` lines of tmp/test-admin.txt (SMOKE_CREDENTIALS names another file), against
// SMOKE_BASE_URL (https://localhost:3000 by default). The report and screenshots of failing steps
// go to tmp/smoke/ (SMOKE_OUT). It exits 1 when anything failed.
import { writeFileSync } from 'node:fs';
import { join } from 'node:path';

import { ALLOW } from './allow.ts';
import {
  CSP_PROBE,
  credentials,
  launch,
  loadRoutes,
  newContext,
  OUT,
  Recorder,
  RUN,
  signIn,
} from './lib.ts';
import type { Allowed, Failure } from './lib.ts';
import { crawl, seeds, unreached } from './pages.ts';
import { spreadTokens } from './tokens.ts';

const wanted = new Set(process.argv.slice(2));
const runs = (name: string) => wanted.size === 0 || wanted.has(name);

const routes = loadRoutes();
const creds = credentials();
const rec = new Recorder(ALLOW);
const browser = await launch();
const report: {
  run: string;
  started: string;
  passes: Record<string, unknown>;
  finished?: string;
  failures?: Failure[];
  allowed?: Allowed[];
  visits?: typeof visits;
  unreached?: string[];
} = { run: RUN, started: new Date().toISOString(), passes: {} };
let visits: Awaited<ReturnType<typeof crawl>> = [];

try {
  const context = await newContext(browser);
  await context.addInitScript(CSP_PROBE);
  const page = await context.newPage();
  rec.attach(page);
  await signIn(page, rec, creds);
  rec.step = 'extra API tokens';
  await spreadTokens(page, rec);

  if (runs('forms')) {
    const { formsPass } = await import('./forms.ts');
    report.passes.forms = await formsPass(page, rec, routes, creds);
  }
  if (runs('webapp')) {
    const { webappPass } = await import('./webapp.ts');
    report.passes.webapp = await webappPass(page, rec);
  }
  if (runs('interact')) {
    const { interactPass } = await import('./interact.ts');
    report.passes.interact = await interactPass(page, rec);
  }
  if (runs('social')) {
    const { socialPass } = await import('./social.ts');
    report.passes.social = await socialPass(browser, page, rec);
  }
  if (runs('gallery')) {
    const { galleryPass } = await import('./gallery.ts');
    report.passes.gallery = await galleryPass(browser, page, rec);
  }
  if (runs('audit')) {
    const { auditPass } = await import('./audit.ts');
    report.passes.audit = await auditPass(browser, page, rec);
  }
  if (runs('pages')) {
    console.log('— pages');
    visits = await crawl(
      page,
      rec,
      routes,
      ['/home', '/settings/profile', '/admin/dashboard', ...seeds(routes)],
      { creds },
    );
    report.passes.pages = { visited: visits.length };
  }
  if (runs('public')) {
    const { downloadsPass } = await import('./public.ts');
    await downloadsPass(context, rec);
  }
  await context.close();

  if (runs('public')) {
    const { publicPass } = await import('./public.ts');
    report.passes.public = await publicPass(browser, rec, routes, creds);
  }
} finally {
  await browser.close();
}

report.finished = new Date().toISOString();
report.failures = rec.failures;
report.allowed = rec.allowed;
report.visits = visits;
const never = visits.length ? unreached(routes, visits) : [];
report.unreached = never;
writeFileSync(join(OUT, 'report.json'), JSON.stringify(report, null, 2));

const lines = [
  `Browser pass ${RUN}: ${rec.failures.length} failures, ${rec.allowed.length} allowed, ${visits.length} pages`,
  `API requests: ${rec.apiSummary()}`,
];
const byStep = new Map<string, Failure[]>();
for (const f of rec.failures)
  byStep.set(f.step, [...(byStep.get(f.step) ?? []), f]);
for (const [step, list] of byStep) {
  lines.push('', step);
  if (list[0]?.from) lines.push(`  (linked from ${list[0].from})`);
  for (const f of list)
    lines.push(
      `  ${f.kind}: ${(f.detail.split('\n', 1)[0] ?? '').slice(0, 300)}${f.shot ? `  (${f.shot})` : ''}`,
    );
}
if (never.length)
  lines.push(
    '',
    `Never reached (${never.length}):`,
    ...never.map((r) => `  ${r}`),
  );
writeFileSync(join(OUT, 'report.txt'), `${lines.join('\n')}\n`);
console.log(`\n${lines[0]}\n${lines[1]}\nReport: ${join(OUT, 'report.txt')}`);
process.exit(rec.failures.length ? 1 : 0);
