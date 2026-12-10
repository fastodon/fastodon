// The signed-out pass: the pages a visitor sees, signing up and resetting a password, and the
// endpoints other servers and apps rely on. Also the CSV downloads a signed-in user can take.
import type {
  APIRequestContext,
  APIResponse,
  Browser,
  BrowserContext,
} from 'playwright';

import type { ApiJson } from './app.ts';
import {
  CSP_PROBE,
  newContext,
  REACHED,
  Recorder,
  RUN,
  settle,
  url,
} from './lib.ts';
import type { AppRoute, Credentials } from './lib.ts';
import { crawl } from './pages.ts';

const AP = 'application/activity+json';

/** Fetches `path` and checks the status and content type; `check` can look at the body. */
async function fetchCheck(
  request: APIRequestContext,
  rec: Recorder,
  path: string,
  {
    accept,
    type,
    status = [200],
    check,
  }: {
    /** The Accept header to send. */
    accept?: string;
    /** The content type the response must have. */
    type?: RegExp;
    status?: number[];
    /** Looks at the body: a problem to report, or null. */
    check?: (response: APIResponse) => Promise<string | null>;
  } = {},
) {
  rec.step = `fetch ${path}${accept ? ` (${accept})` : ''}`;
  REACHED.add(path);
  rec.from = null;
  let response: APIResponse;
  try {
    response = await request.get(url(path), {
      headers: accept ? { Accept: accept } : {},
      maxRedirects: 0,
    });
  } catch (error) {
    const message = error instanceof Error ? error.message : String(error);
    rec.fail('fetch', `${path}: ${message.split('\n', 1)[0]}`);
    return null;
  }
  const got = response.status();
  const contentType = response.headers()['content-type'] ?? '';
  if (!status.includes(got))
    rec.fail(`http ${got}`, `GET ${path} (expected ${status.join('/')})`);
  else if (type && !type.test(contentType))
    rec.fail(
      'content type',
      `GET ${path}: ${contentType || 'none'}, expected ${type}`,
    );
  else if (check) {
    const problem = await check(response).catch((error: unknown) =>
      error instanceof Error ? error.message : String(error),
    );
    if (problem) rec.fail('content', `GET ${path}: ${problem}`);
  }
  return response;
}

export async function downloadsPass(context: BrowserContext, rec: Recorder) {
  console.log('— downloads');
  for (const name of [
    'follows',
    'lists',
    'mutes',
    'blocks',
    'domain_blocks',
    'bookmarks',
  ]) {
    await fetchCheck(context.request, rec, `/settings/exports/${name}.csv`, {
      type: /text\/csv/,
    });
  }
  // Upstream routes the filters export as JSON: `constraints: { format: :json }`.
  await fetchCheck(
    context.request,
    rec,
    '/settings/exports/custom_filters.json',
    { type: /json/ },
  );
  await fetchCheck(
    context.request,
    rec,
    '/admin/export_domain_blocks/export.csv',
    { type: /text\/csv/ },
  );
  await fetchCheck(
    context.request,
    rec,
    '/admin/export_domain_allows/export.csv',
    { type: /text\/csv/ },
  );
}

/** A hashtag in use here, from the local timeline; null when no local post has one. */
async function usedTag(request: APIRequestContext): Promise<string | null> {
  const response = await request
    .get(url('/api/v1/timelines/public?local=true&limit=40'))
    .catch(() => null);
  const statuses: ApiJson[] = response?.ok() ? await response.json() : [];
  return (
    statuses
      .flatMap((status) => status.tags ?? [])
      .map((tag: ApiJson) => tag.name)[0] ?? null
  );
}

export async function publicPass(
  browser: Browser,
  rec: Recorder,
  routes: AppRoute[],
  creds: Credentials,
) {
  console.log('— signed out');
  const context = await newContext(browser);
  await context.addInitScript(CSP_PROBE);
  const page = await context.newPage();
  const visitor = new Recorder(rec.allow);
  visitor.attach(page);

  const instance = await (
    await context.request.get(url('/api/v2/instance'))
  )
    .json()
    .catch(() => ({}));
  const domain = instance.domain ?? new URL(url('/')).host;
  const me = await (
    await context.request.get(
      url(
        `/api/v1/accounts/lookup?acct=${encodeURIComponent(creds.email.split('@', 1)[0] ?? '')}`,
      ),
    )
  )
    .json()
    .catch(() => null);
  const username = me?.username ?? process.env.SMOKE_USERNAME ?? 'testadmin';
  const statuses = await (
    await context.request.get(
      url(`/api/v1/accounts/${me?.id}/statuses?limit=5&exclude_replies=true`),
    )
  )
    .json()
    .catch(() => []);
  // Not a boost: a boost's page redirects to the original and its embed is a 404, as upstream's
  // StatusesController#verify_embed_allowed has it.
  const statusId = Array.isArray(statuses)
    ? statuses.find((s) => s.visibility === 'public' && !s.reblog)?.id
    : null;
  const tag = await usedTag(context.request);
  if (!tag)
    console.log('  no local post has a hashtag: hashtag pages not checked');

  const start = [
    '/',
    '/about',
    '/privacy-policy',
    '/terms-of-service',
    '/explore',
    '/public/local',
    '/public',
    '/directory',
    `/@${username}`,
    `/@${username}/with_replies`,
    `/@${username}/media`,
    ...(statusId
      ? [`/@${username}/${statusId}`, `/@${username}/${statusId}/embed`]
      : []),
    ...(tag ? [`/tags/${tag}`] : []),
    '/auth/sign_in',
    '/auth/sign_up',
    '/auth/password/new',
    '/auth/confirmation/new',
    '/remote_interaction_helper',
  ];
  await crawl(page, visitor, routes, start, { perRoute: 2, max: 200 });

  visitor.step = 'sign up';
  await page.goto(url('/auth/sign_up'));
  await settle(page);
  if (await page.$('#user_account_attributes_username')) {
    await page.fill('#user_account_attributes_username', RUN);
    await page.fill('#user_email', `${RUN}@example.com`);
    const password = `${RUN}-Pass-${Math.random().toString(36).slice(2)}`;
    await page.fill('#user_password', password);
    await page.fill('#user_password_confirmation', password);
    for (const box of await page.$$('form input[type=checkbox]'))
      await box.check().catch(() => {});
    const reason = await page.$('#user_invite_request_attributes_text');
    if (reason) await reason.fill(`${RUN} signing up`);
    await Promise.all([
      page.waitForNavigation({ timeout: 20000 }).catch(() => {}),
      page.click('form button[type=submit]'),
    ]);
    await settle(page);
    const errors = await page.$$eval(
      '.field_with_errors, .error_notification, .flash-message.alert',
      (n: HTMLElement[]) => n.map((x) => x.innerText.trim()),
    );
    if (errors.length)
      visitor.fail(
        'form refused',
        `sign up: ${errors.join(' | ').slice(0, 400)}`,
      );
    else console.log(`  ok sign up → ${new URL(page.url()).pathname}`);
    // A new account is signed in; leave it.
    await context.clearCookies();
  } else {
    console.log('  (sign-up form not offered: registrations are closed)');
  }

  visitor.step = 'request a password reset';
  await page.goto(url('/auth/password/new'));
  await settle(page);
  await page.fill('#user_email', `${RUN}@example.com`).catch(() => {});
  await Promise.all([
    page.waitForNavigation({ timeout: 20000 }).catch(() => {}),
    page.click('form button[type=submit]').catch(() => {}),
  ]);
  await settle(page);

  console.log('— protocol');
  const r = context.request;
  await fetchCheck(
    r,
    visitor,
    `/.well-known/webfinger?resource=${encodeURIComponent(`acct:${username}@${domain}`)}`,
    {
      type: /json/,
      check: async (res) =>
        ((await res.json()) as ApiJson).subject ? null : 'no subject',
    },
  );
  await fetchCheck(r, visitor, '/.well-known/host-meta', { type: /xml/ });
  await fetchCheck(r, visitor, '/.well-known/nodeinfo', { type: /json/ });
  await fetchCheck(r, visitor, '/nodeinfo/2.0', { type: /json/ });
  await fetchCheck(r, visitor, '/.well-known/oauth-authorization-server', {
    type: /json/,
  });
  await fetchCheck(r, visitor, '/manifest', { type: /json/ });
  await fetchCheck(r, visitor, '/actor', {
    accept: AP,
    type: /activity\+json|ld\+json/,
  });
  // With the admin's "require signatures" set to actors or all, upstream answers an unsigned
  // fetch of an actor with 401 and the reason; otherwise with the Person.
  await fetchCheck(r, visitor, `/users/${username}`, {
    accept: AP,
    status: [200, 401],
    check: async (res) => {
      const body = await res.json();
      if (res.status() === 401)
        return body.error ? null : '401 without the reason';
      return body.type === 'Person' ? null : 'not a Person';
    },
  });
  for (const collection of [
    'outbox',
    'followers',
    'following',
    'collections/featured',
    'collections/tags',
  ]) {
    await fetchCheck(r, visitor, `/users/${username}/${collection}`, {
      accept: AP,
      type: /activity\+json|ld\+json/,
    });
  }
  if (statusId) {
    await fetchCheck(r, visitor, `/users/${username}/statuses/${statusId}`, {
      accept: AP,
      type: /activity\+json|ld\+json/,
    });
    await fetchCheck(
      r,
      visitor,
      `/users/${username}/statuses/${statusId}/activity`,
      { accept: AP, type: /activity\+json|ld\+json/ },
    );
    await fetchCheck(
      r,
      visitor,
      `/users/${username}/statuses/${statusId}/replies`,
      { accept: AP, type: /activity\+json|ld\+json/ },
    );
    await fetchCheck(
      r,
      visitor,
      `/api/oembed?url=${encodeURIComponent(url(`/@${username}/${statusId}`))}`,
      { type: /json/ },
    );
  }
  await fetchCheck(r, visitor, `/@${username}.rss`, { type: /rss\+xml|xml/ });
  if (tag)
    await fetchCheck(r, visitor, `/tags/${tag}.rss`, { type: /rss\+xml|xml/ });
  for (const path of [
    '/api/v1/instance',
    '/api/v2/instance',
    '/api/v1/instance/peers',
    '/api/v1/instance/activity',
    '/api/v1/instance/rules',
    '/api/v1/instance/extended_description',
    '/api/v1/instance/privacy_policy',
    '/api/v1/custom_emojis',
    '/api/v1/trends/tags',
    '/api/v1/trends/statuses',
    '/api/v1/trends/links',
    '/api/v1/directory',
    '/api/v1/timelines/public?local=true',
    ...(tag ? [`/api/v1/timelines/tag/${tag}`] : []),
  ]) {
    await fetchCheck(r, visitor, path, { type: /json/, status: [200] });
  }
  // Published only when the admin chose to show the moderated servers; upstream answers 404 when not.
  await fetchCheck(r, visitor, '/api/v1/instance/domain_blocks', {
    status: [200, 404],
  });
  for (const path of [
    '/robots.txt',
    '/health',
    '/custom.css',
    '/sw.js',
    '/sounds/boop.ogg',
    '/emoji/1f600.svg',
    '/avatars/original/missing.png',
    '/headers/original/missing.png',
  ]) {
    await fetchCheck(r, visitor, path);
  }

  rec.failures.push(
    ...visitor.failures.map((f) => ({ ...f, step: `signed out: ${f.step}` })),
  );
  rec.allowed.push(...visitor.allowed);
  await context.close();
  return { done: true };
}
