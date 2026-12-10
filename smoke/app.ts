// Helpers for driving the web app the way a person does: through its own buttons, found by the
// names a screen reader would read.
import { join } from 'node:path';

import type { Page, Response } from 'playwright';

import { OUT, settle, url } from './lib.ts';
import type { Recorder } from './lib.ts';

/**
 * A parsed API response. The passes read the fields they check and fail when one is missing, so
 * the entities are not typed here.
 */
// oxlint-disable-next-line typescript/no-explicit-any
export type ApiJson = any;

/** A button's, link's or menu item's accessible name, or a pattern for it. */
export type Name = string | RegExp;

export const OTHER = process.env.SMOKE_OTHER_ACCOUNT || 'admin';
let shots = 0;

export async function act(
  page: Page,
  rec: Recorder,
  name: string,
  fn: () => Promise<unknown>,
  { also = [] }: { also?: Page[] } = {},
) {
  rec.step = `app: ${name}`;
  rec.from = null;
  rec.stepFailures = 0;
  let ok = true;
  await rec.pace();
  await discardDraft(page).catch(() => {});
  try {
    await fn();
  } catch (error) {
    ok = false;
    const lines = (
      error instanceof Error ? error.message : String(error)
    ).split('\n');
    const waited = lines
      .filter((line) =>
        /waiting for|intercepts|not visible|not enabled/.test(line),
      )
      .slice(-2)
      .map((line) => line.trim());
    rec.fail(
      'ui',
      `${name}: ${[lines[0], ...waited].join(' — ').slice(0, 400)}`,
    );
  }
  await settle(page, 300);
  if (rec.stepFailures) {
    shots += 1;
    const file = `shots/app-${String(shots).padStart(3, '0')}.png`;
    await page.screenshot({ path: join(OUT, file) }).catch(() => {});
    for (const [i, other] of also.entries())
      await other
        .screenshot({
          path: join(OUT, file.replace(/\.png$/, `-${i + 2}.png`)),
        })
        .catch(() => {});
    for (const failure of rec.failures.slice(-rec.stepFailures))
      failure.shot = file;
  }
  // Leave no menu or dialog open for the next action.
  await page.keyboard.press('Escape').catch(() => {});
  console.log(`  ${ok && !rec.stepFailures ? 'ok' : '✗'} ${name}`);
  return ok;
}

/** Runs `trigger` and waits for the API request it must send. */
export async function expectCall(
  page: Page,
  method: string,
  path: RegExp,
  trigger: () => Promise<unknown>,
  timeout = 15000,
): Promise<Response> {
  const waiting = page
    .waitForResponse(
      (r) =>
        r.request().method() === method && path.test(new URL(r.url()).pathname),
      { timeout },
    )
    .catch(() => null);
  await trigger();
  const response = await waiting;
  if (!response)
    throw new Error(`no ${method} ${path.source} request was sent`);
  return response;
}

/** Navigates inside the web app, as a click on a link would. */
export async function go(page: Page, path: string) {
  if (
    await page
      .evaluate(
        () =>
          !!document.querySelector(
            '#mastodon [role=main], #mastodon main, #mastodon .columns-area',
          ),
      )
      .catch(() => false)
  ) {
    await page.evaluate((target) => {
      window.history.pushState({}, '', target);
      window.dispatchEvent(new PopStateEvent('popstate', { state: {} }));
    }, path);
  } else {
    await page.goto(url(path));
  }
  await settle(page, 800);
}

export const main = (page: Page) =>
  page
    .locator('#mastodon [role=main], #mastodon main, #mastodon .columns-area')
    .first();
export const composer = (page: Page) =>
  page.locator('form:has(#composer-text)').first();
export const publish = (page: Page) =>
  composer(page).locator('button[type=submit]').first();
export const post = (page: Page, text: Name) =>
  page.locator('article[data-id]', { hasText: text }).first();
export const menuItem = (page: Page, name: Name) =>
  page.getByRole('menu').last().getByRole('menuitem', { name }).first();
// Modals: the modal root, or a dialog that is not the composer (which is a form with that role).
export const dialogButton = (page: Page, name: Name) =>
  page
    .locator('.modal-root, [role=dialog]:not(form), [role=alertdialog]')
    .getByRole('button', { name })
    .last();

export async function discardDraft(page: Page) {
  const close = page
    .locator('form[role=dialog]')
    .getByRole('button', { name: /^close$/i })
    .first();
  if (await close.isVisible().catch(() => false)) {
    await close.click();
    await confirmIfAsked(page, /^(discard|delete|close|yes|ok)/i);
    await settle(page, 300);
  }
}

export async function openComposer(page: Page) {
  if (
    !(await page
      .locator('#composer-text')
      .isVisible()
      .catch(() => false))
  ) {
    await page
      .getByRole('button', { name: /^new post$/i })
      .first()
      .click();
    // A draft left from an earlier step (a reply, say) is asked about first.
    await confirmIfAsked(page, /^delete draft$/i);
  }
  await page.locator('#composer-text').waitFor({ timeout: 10000 });
}

export async function publishPost(
  page: Page,
  text: string,
  extra: () => Promise<unknown> = async () => {},
): Promise<ApiJson> {
  await openComposer(page);
  await page.locator('#composer-text').fill(text);
  await extra();
  const response = await expectCall(page, 'POST', /^\/api\/v1\/statuses$/, () =>
    publish(page).click(),
  );
  return response.json();
}

export async function postMenu(page: Page, text: Name, item: Name) {
  await post(page, text)
    .getByRole('button', { name: /^more$/i })
    .click();
  await menuItem(page, item).click();
}

export async function confirmIfAsked(page: Page, name: Name) {
  const button = dialogButton(page, name);
  if (
    await button.waitFor({ state: 'visible', timeout: 2000 }).then(
      () => true,
      () => false,
    )
  )
    await button.click();
}

// Upstream allows 30 deletions (and unboosts) per account in 30 minutes (Rack::Attack's
// throttle_api_delete). A tidy stops while this many are left, for the deletions the steps of a
// following run make, and leaves the remaining posts to a later run's tidy.
const DELETE_RESERVE = 6;

/**
 * Deletes the signed-in account's posts from smoke runs, this one's and any an earlier run left,
 * through the API with the web app's own access token, as the web app itself would. Not a check:
 * it keeps a test server from filling up with these runs' posts.
 */
export async function tidyPosts(page: Page) {
  return page.evaluate(async (reserve: number) => {
    const state: ApiJson = JSON.parse(
      document.getElementById('initial-state')?.textContent ?? '{}',
    );
    const me = state.meta?.me;
    const headers = { Authorization: `Bearer ${state.meta?.access_token}` };
    // A run marks its posts with "smoke" and the time it started in base 36 (RUN in lib.ts).
    const since = Date.now() - 365 * 24 * 60 * 60 * 1000;
    const fromRun = (text: string) =>
      [...text.matchAll(/\bsmoke([0-9a-z]{8})\b/g)].some(([, time]) => {
        const started = parseInt(time ?? '', 36);
        return started > since && started <= Date.now();
      });
    let maxId = '';
    let deleted = 0;
    let left = 0;
    let allowed = Infinity;
    for (let pageCount = 0; pageCount < 20; pageCount += 1) {
      const response = await fetch(
        `/api/v1/accounts/${me}/statuses?limit=40${maxId ? `&max_id=${maxId}` : ''}`,
        { headers },
      );
      const statuses: ApiJson[] = response.ok ? await response.json() : [];
      if (!statuses.length) break;
      for (const status of statuses) {
        if (
          status.reblog ||
          !fromRun(`${status.content} ${status.spoiler_text}`)
        )
          continue;
        if (allowed <= reserve) {
          left += 1;
          continue;
        }
        const gone = await fetch(`/api/v1/statuses/${status.id}`, {
          method: 'DELETE',
          headers,
        });
        if (gone.ok) deleted += 1;
        else left += 1;
        // The response reports the throttle with the fewest requests left: the deletions'.
        const remaining = gone.headers.get('x-ratelimit-remaining');
        if (gone.status === 429) allowed = 0;
        else if (remaining !== null) allowed = Number(remaining);
      }
      maxId = statuses.at(-1).id;
    }
    return { deleted, left };
  }, DELETE_RESERVE);
}

/** Tidies the page's account as a step of its own, and says what it left for a later run. */
export async function tidyUp(
  page: Page,
  rec: Recorder,
  pass: string,
  whose = 'posts',
) {
  rec.step = `${pass}: tidy`;
  const { deleted, left } = await tidyPosts(page).catch(() => ({
    deleted: 0,
    left: 0,
  }));
  console.log(
    `  tidied ${deleted} smoke ${whose}${left ? `, left ${left} for a later run (upstream allows 30 deletions in 30 minutes)` : ''}`,
  );
}

/** The signed-in account and the web app's access token, from its initial state. */
export async function session(page: Page) {
  return page.evaluate(() => {
    const state: ApiJson = JSON.parse(
      document.getElementById('initial-state')?.textContent ?? '{}',
    );
    const id: string = state.meta?.me;
    return {
      id,
      username: state.accounts?.[id]?.username as string,
      token: state.meta?.access_token as string,
    };
  });
}

/**
 * Calls the API from the page with the web app's own token, as the web app does. For setting up
 * and tidying data, never as the check itself.
 */
export async function api(
  page: Page,
  method: string,
  path: string,
  body?: unknown,
): Promise<{ status: number; json: ApiJson }> {
  return page.evaluate(
    async ({ method, path, body }) => {
      const state: ApiJson = JSON.parse(
        document.getElementById('initial-state')?.textContent ?? '{}',
      );
      const response = await fetch(path, {
        method,
        headers: {
          Authorization: `Bearer ${state.meta?.access_token}`,
          ...(body ? { 'Content-Type': 'application/json' } : {}),
        },
        body: body ? JSON.stringify(body) : undefined,
      });
      const text = await response.text();
      let json: ApiJson = null;
      try {
        json = JSON.parse(text);
      } catch {}
      return { status: response.status, json };
    },
    { method, path, body },
  );
}

/** The element that has keyboard focus, described well enough to check where focus went. */
export async function focused(page: Page) {
  return page.evaluate(() => {
    const el = document.activeElement;
    return {
      tag: el?.tagName.toLowerCase(),
      id: el?.id ?? '',
      role: el?.getAttribute('role') ?? '',
      label: (el?.getAttribute('aria-label') ?? el?.textContent ?? '')
        .trim()
        .slice(0, 120),
      post: el?.closest<HTMLElement>('article[data-id]')?.dataset.id ?? null,
    };
  });
}

/** Moves keyboard focus off any field, so single-key shortcuts reach the app. */
export async function blur(page: Page) {
  await page.evaluate(() => {
    if (document.activeElement instanceof HTMLElement)
      document.activeElement.blur();
  });
}
