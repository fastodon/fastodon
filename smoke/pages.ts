// The page pass: opens every page upstream routes to, then every same-site link those pages show,
// and reports what failed on each.
import { join } from 'node:path';

import type { Page } from 'playwright';

import {
  matchRoute,
  OUT,
  ORIGIN,
  pathOf,
  REACHED,
  routeName,
  settle,
  signIn,
  url,
} from './lib.ts';
import type { AppRoute, Credentials, Recorder } from './lib.ts';

/** One page the crawl loaded, for the report. */
export interface Visit {
  path: string;
  status: number;
  landed: string;
  from: string | null;
  inApp: boolean;
  route: string | null;
}

/** A page waiting to be visited, with the page that linked to it. */
interface Queued {
  path: string;
  from: string | null;
  app?: boolean;
}

/** Controllers that answer machines, not people: checked by the protocol pass instead. */
export const NOT_PAGES = [
  /^activitypub\//,
  /^well_known\//,
  /^api\//,
  /^health$/,
  /^robots$/,
  /^manifests$/,
  /^custom_css$/,
  /^instance_actors$/,
  /^oauth\/userinfo$/,
  /^doorkeeper\/token_info$/,
  /^media_proxy$/,
  /^media$/,
  /^emojis$/,
  /^backups$/,
  /^settings\/exports\//,
  /^redirect\//,
];

/** Same-site links not to follow while signed in, and why. */
const DO_NOT_FOLLOW = [
  /^\/auth\/sign_out/, // signs out
  /^\/auth\/cancel/, // cancels sign-up
  /security_key_options|security_keys\/options/, // WebAuthn JSON for the sign-in script
  /^\/(api|packs|assets|system|media_proxy|sw\.js)\b/, // files and JSON, not pages
  /^\/settings\/exports\/.+\.csv/, // downloads, checked by the protocol pass
  /^\/admin\/export_domain_(allows|blocks)\/export/, // downloads
  /^\/backups\/\d+\/download/, // downloads
  /^\/(users|ap\/users)\//, // ActivityPub documents
  /\.(json|xml|rss|atom|csv|txt|png|jpe?g|gif|webp|svg|mp4|webm|mp3|ogg)(\?|$)/,
];

export function seeds(routes: AppRoute[]) {
  const seen = new Set<string>();
  const list: string[] = [];
  for (const route of routes) {
    if (!route.verb.split('|').includes('GET')) continue;
    if (NOT_PAGES.some((re) => re.test(route.controller))) continue;
    const spec = route.spec.replace('(.:format)', '').replace('(/*any)', '');
    if (/[:*(]/.test(spec)) continue;
    if (DO_NOT_FOLLOW.some((re) => re.test(spec))) continue;
    if (seen.has(spec)) continue;
    seen.add(spec);
    list.push(spec);
  }
  return list;
}

/**
 * Visits `start` and every link reached from it, breadth first. A route is visited at most
 * `perRoute` times, and each distinct set of query keys on it once, so lists and filters are
 * covered without walking every page of every list.
 *
 * Links inside the web app are followed inside it, as a click would: reloading the app for each
 * costs a dozen API calls, and upstream allows a token 300 every five minutes.
 */
export async function crawl(
  page: Page,
  rec: Recorder,
  routes: AppRoute[],
  start: string[],
  {
    creds,
    perRoute = 3,
    max = 1500,
    visits = [],
  }: {
    creds?: Credentials;
    perRoute?: number;
    max?: number;
    visits?: Visit[];
  } = {},
): Promise<Visit[]> {
  rec.paced = true;
  const pages: Queued[] = start.map((path) => ({ path, from: null }));
  const app: Queued[] = [];
  const queued = new Set(start);
  const perKey = new Map<string, number>();
  const perSpec = new Map<string, number>();
  let shot = visits.length;

  while ((pages.length || app.length) && visits.length < max) {
    const inApp = await page
      .evaluate(() => !!document.querySelector('#mastodon .ui'))
      .catch(() => false);
    const next =
      (inApp && app.length) || !pages.length ? app.shift() : pages.shift();
    if (!next) break;
    const { path, from } = next;
    const route = matchRoute(routes, path);
    const query = [...new URL(url(path)).searchParams.keys()].sort().join('&');
    const key = route
      ? `${route.spec}?${query}`
      : `unmatched ${path.split('?', 1)[0]}`;
    const specKey = route ? route.spec : key;
    if ((perKey.get(key) ?? 0) >= (query ? 1 : perRoute)) continue;
    if ((perSpec.get(specKey) ?? 0) >= perRoute * 4) continue;
    perKey.set(key, (perKey.get(key) ?? 0) + 1);
    perSpec.set(specKey, (perSpec.get(specKey) ?? 0) + 1);

    rec.step = `GET ${path}`;
    rec.from = from;
    let status = 0;
    let landed = path;
    let clientSide = !!next.app && inApp;
    for (let attempt = 0; attempt < 3; attempt += 1) {
      rec.stepFailures = 0;
      rec.throttledUntil = 0;

      if (clientSide) {
        status = 200;
        await page.evaluate((target) => {
          window.history.pushState({}, '', target);
          window.dispatchEvent(new PopStateEvent('popstate', { state: {} }));
        }, path);
      } else {
        try {
          const response = await page.goto(url(path), {
            waitUntil: 'domcontentloaded',
            timeout: 30000,
          });
          status = response?.status() ?? 0;
        } catch (error) {
          const message =
            error instanceof Error ? error.message : String(error);
          // An error status already reported by the response listener aborts the load too.
          if (!/ERR_HTTP_RESPONSE_CODE_FAILURE/.test(message))
            rec.fail('navigation', message.split('\n', 1)[0] ?? message);
        }
      }
      await settle(page, clientSide ? 700 : 400);
      landed = pathOf(page.url());
      if (
        creds &&
        landed.startsWith('/auth/sign_in') &&
        !path.startsWith('/auth/')
      ) {
        rec.fail('signed out', `${path} sent the browser to ${landed}`);
        await signIn(page, rec, creds);
        rec.step = `GET ${path}`;
      }
      if (status === 200 && (await isErrorPage(page)))
        rec.fail('error page', `${path} rendered an error page with 200`);
      const appError = await page
        .evaluate(() => {
          const node = document.querySelector<HTMLElement>(
            '#mastodon .error-column, #mastodon .error-boundary',
          );
          return node
            ? node.innerText.trim().replace(/\s+/g, ' ').slice(0, 300)
            : null;
        })
        .catch(() => null);
      if (appError) rec.fail('app error', `${path}: ${appError}`);
      if (!rec.throttledUntil) break;
      // Throttled: what this visit saw is not the page's own doing. Wait out the limit, then load
      // the page afresh.
      rec.discardStep();
      const wait =
        Math.min(rec.throttledUntil - Date.now(), 6 * 60 * 1000) + 1000;
      console.log(
        `  … rate limited; waiting ${Math.ceil(wait / 1000)}s before visiting ${path} again`,
      );
      await page.waitForTimeout(Math.max(wait, 1000));
      clientSide = false;
    }
    visits.push({
      path,
      status,
      landed,
      from,
      inApp: clientSide,
      route: route ? routeName(route) : null,
    });
    REACHED.add(path);
    if (rec.stepFailures) {
      shot += 1;
      const name = `shots/${String(shot).padStart(4, '0')}.png`;
      await page
        .screenshot({ path: join(OUT, name), fullPage: true })
        .catch(() => {});
      for (const failure of rec.failures.slice(-rec.stepFailures))
        failure.shot = name;
    }
    process.stdout.write(
      `${String(visits.length).padStart(4)} ${clientSide ? 'app' : status} ${path}\n`,
    );

    if (new URL(page.url()).origin !== ORIGIN) continue;
    const links = await page
      .$$eval('a[href]', (anchors: HTMLAnchorElement[]) =>
        anchors
          .filter(
            (a) =>
              !a.dataset.method || a.dataset.method.toLowerCase() === 'get',
          )
          .filter((a) => !a.hasAttribute('download') && a.target !== '_blank')
          .map((a) => ({ href: a.href, app: !!a.closest('#mastodon') })),
      )
      .catch(() => []);
    for (const link of links) {
      let parsed: URL;
      try {
        parsed = new URL(link.href);
      } catch {
        continue;
      }
      if (parsed.origin !== ORIGIN) continue;
      const target = parsed.pathname + parsed.search;
      if (queued.has(target) || DO_NOT_FOLLOW.some((re) => re.test(target)))
        continue;
      queued.add(target);
      (link.app ? app : pages).push({
        path: target,
        from: path,
        app: link.app,
      });
    }
  }
  rec.paced = false;
  return visits;
}

async function isErrorPage(page: Page) {
  return page
    .evaluate(() => {
      const text = document.body?.innerText ?? '';
      return (
        /We're sorry, but something went wrong|This page is not correct|Internal Server Error/.test(
          text,
        ) && !!document.querySelector('.error-page, .dialog img, body.error')
      );
    })
    .catch(() => false);
}

/** Route patterns that were never visited, for the coverage list. */
export function unreached(routes: AppRoute[], visits: Visit[]) {
  const hit = new Set(
    visits.flatMap((v) => (v.route === null ? [] : [v.route])),
  );
  for (const path of REACHED) {
    const route = matchRoute(routes, path);
    if (route) hit.add(routeName(route));
  }
  const out: string[] = [];
  const seen = new Set<string>();
  for (const route of routes) {
    if (!route.verb.split('|').includes('GET')) continue;
    if (NOT_PAGES.some((re) => re.test(route.controller))) continue;
    const name = routeName(route);
    if (hit.has(name) || seen.has(name)) continue;
    seen.add(name);
    out.push(name);
  }
  return out;
}
