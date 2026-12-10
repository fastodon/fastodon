// More API tokens for the signed-in account, so a run waits less for upstream's rate limit.
//
// Rack::Attack allows 300 API requests per token and 1,500 per account in five minutes. The web
// app's reads (GET) are spread over its session's token and four more; its writes keep the
// session's token, so posts still name the web app as theirs. The tokens belong to applications
// with the read scope made on the Development page (/settings/applications), as a person would
// make one, and are kept in tmp/smoke/tokens.json for later runs. Signing in again for more
// sessions would not do: upstream allows 25 sign-ins per address in an hour.
import { chmodSync, existsSync, readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';

import type { Page } from 'playwright';

import { OUT, settle, url } from './lib.ts';
import type { Recorder } from './lib.ts';

const FILE = join(OUT, 'tokens.json');
const NAMES = [1, 2, 3, 4].map((n) => `Smoke API reads ${n}`);

/** The token of the application with this name, made first if the account has none. */
async function tokenFor(page: Page, name: string) {
  const link = page.getByRole('link', { name, exact: true }).first();
  await page.goto(url('/settings/applications'));
  await settle(page);
  if (!(await link.isVisible().catch(() => false))) {
    await page.goto(url('/settings/applications/new'));
    await settle(page);
    await page.locator('#doorkeeper_application_name').fill(name);
    // Upstream's form starts with the profile scope alone.
    await page.locator('input[type=checkbox][value="read"]').check();
    await page.getByRole('button', { name: /^submit$/i }).click();
    await settle(page);
    await page.goto(url('/settings/applications'));
    await settle(page);
  }
  await link.click();
  await settle(page);
  // The application's page shows the account's token for it, making one if there is none.
  const code = page
    .locator('tr', { has: page.locator('th', { hasText: /access token/i }) })
    .locator('code');
  const token = (await code.textContent({ timeout: 10000 }))?.trim();
  if (!token) throw new Error(`no access token shown for ${name}`);
  return token;
}

/** Gives the page's account its extra tokens and has the recorder spread reads over them. */
export async function spreadTokens(page: Page, rec: Recorder) {
  await page.goto(url('/home'));
  await settle(page, 800);
  const { me, session } = await page.evaluate(() => {
    const { meta } = JSON.parse(
      document.getElementById('initial-state')?.textContent ?? '{}',
    ) as { meta: { me: string; access_token: string } };
    return { me: meta.me, session: meta.access_token };
  });
  // Each account's tokens, by application name.
  const saved: Record<string, Record<string, string>> = existsSync(FILE)
    ? JSON.parse(readFileSync(FILE, 'utf8'))
    : {};
  const tokens = { ...saved[me] };
  for (const name of NAMES) {
    const token = tokens[name];
    const works =
      token &&
      (await page.evaluate(
        async (t: string) =>
          (
            await fetch('/api/v1/accounts/verify_credentials', {
              headers: { Authorization: `Bearer ${t}` },
            })
          ).status === 200,
        token,
      ));
    if (!works) tokens[name] = await tokenFor(page, name);
  }
  saved[me] = tokens;
  writeFileSync(FILE, JSON.stringify(saved, null, 2), { mode: 0o600 });
  chmodSync(FILE, 0o600);
  rec.share(
    session,
    NAMES.map((name) => tokens[name] ?? ''),
  );
  console.log(`  API reads spread over ${NAMES.length + 1} tokens`);
}
