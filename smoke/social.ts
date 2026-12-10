// The social pass: what happens between two accounts. A second, local account (the helper) is
// made once through an invite and the admin's confirmation, then kept and reused: its sign-in is
// stored in OUT/helper.txt. With it the pass checks follows and follow requests, mentions, likes,
// boosts, quotes, poll votes, private mentions, edits of boosted posts and lists, and that each
// shows up for the other account where people look for it: notifications, conversations, feeds.
import { existsSync, readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';

import type { Browser, Page } from 'playwright';

import {
  act,
  api,
  composer,
  confirmIfAsked,
  expectCall,
  go,
  main,
  menuItem,
  openComposer,
  post,
  publish,
  publishPost,
  session,
  tidyUp,
} from './app.ts';
import { CSP_PROBE, newContext, OUT, RUN, settle, signIn, url } from './lib.ts';
import type { Recorder } from './lib.ts';

/** The second account: its username and how it signs in. */
interface Helper {
  username: string;
  email: string;
  password: string;
}

const HELPER_FILE = join(OUT, 'helper.txt');
const HELPER_NAME = 'Smoke Helper';

function readHelper(): Helper | null {
  if (!existsSync(HELPER_FILE)) return null;
  const text = readFileSync(HELPER_FILE, 'utf8');
  const field = (name: string) =>
    new RegExp(`^${name}:\\s*(.+)$`, 'mi').exec(text)?.[1]?.trim();
  const [username, email, password] = ['Username', 'Email', 'Password'].map(
    field,
  );
  return username && email && password ? { username, email, password } : null;
}

/** Makes the helper account through an invite, as someone invited would, and confirms it as the admin. */
async function createHelper(
  page: Page,
  helperPage: Page,
  rec: Recorder,
): Promise<Helper> {
  const suffix = Math.random().toString(36).slice(2, 6);
  const username = `smokehelper${suffix}`;
  const creds = {
    username,
    email: `${username}@example.com`,
    password: `${RUN}-${Math.random().toString(36).slice(2)}-Hx9`,
  };

  rec.step = 'helper: invite';
  await page.goto(url('/invites'));
  await settle(page);
  await page.selectOption('#invite_max_uses', '1').catch(() => {});
  await Promise.all([
    page.waitForNavigation({ timeout: 20000 }).catch(() => {}),
    page.getByRole('button', { name: /generate invite link/i }).click(),
  ]);
  await settle(page);
  const link = await page.$$eval(
    'table tbody tr input',
    (inputs: HTMLInputElement[]) =>
      inputs.map((i) => i.value).find((v) => /\/invite\//.test(v)),
  );
  if (!link) throw new Error('no invite link was made');

  rec.step = 'helper: sign up with the invite';
  await helperPage.goto(link);
  await settle(helperPage);
  // Server rules come first when there are any.
  const accept = helperPage
    .getByRole('button', { name: /^accept$/i })
    .or(helperPage.getByRole('link', { name: /^accept$/i }))
    .first();
  if (await accept.isVisible().catch(() => false)) {
    await Promise.all([
      helperPage.waitForNavigation({ timeout: 20000 }).catch(() => {}),
      accept.click(),
    ]);
    await settle(helperPage);
  }
  // The server turns away a sign-up sent within three seconds of the form being shown.
  const shownAt = Date.now();
  await helperPage.fill('#user_account_attributes_username', username);
  await helperPage.fill('#user_email', creds.email);
  await helperPage.fill('#user_password', creds.password);
  await helperPage.fill('#user_password_confirmation', creds.password);
  for (const box of await helperPage.$$('form input[type=checkbox]'))
    await box.check().catch(() => {});
  await helperPage.waitForTimeout(Math.max(0, 3500 - (Date.now() - shownAt)));
  await Promise.all([
    helperPage.waitForNavigation({ timeout: 20000 }).catch(() => {}),
    helperPage.click('form button[type=submit]'),
  ]);
  await settle(helperPage);
  const refused = await helperPage.$$eval(
    '.field_with_errors, .error_notification, .flash-message.alert',
    (n: HTMLElement[]) => n.map((x) => x.innerText.trim()).join(' | '),
  );
  if (refused) throw new Error(`sign-up refused: ${refused.slice(0, 300)}`);
  await helperPage.context().clearCookies();

  rec.step = 'helper: confirm as the admin';
  await page.goto(url(`/admin/accounts?username=${username}`));
  await settle(page);
  await page
    .locator(`a[href^="/admin/accounts/"]`, { hasText: username })
    .first()
    .click();
  await settle(page);
  for (const name of [/^confirm$/i, /^approve$/i]) {
    const control = page
      .getByRole('link', { name })
      .or(page.getByRole('button', { name }))
      .first();
    if (await control.isVisible().catch(() => false)) {
      await Promise.all([
        page.waitForNavigation({ timeout: 20000 }).catch(() => {}),
        control.click(),
      ]);
      await settle(page);
    }
  }
  writeFileSync(
    HELPER_FILE,
    `Username: ${creds.username}\nEmail: ${creds.email}\nPassword: ${creds.password}\n`,
    { mode: 0o600 },
  );
  return creds;
}

/** Signs the helper in, making the account first when there is none yet or it was lost. */
export async function helperSession(
  page: Page,
  helperPage: Page,
  rec: Recorder,
): Promise<Helper> {
  let creds = readHelper();
  if (creds) {
    try {
      await signIn(helperPage, rec, creds);
      return creds;
    } catch {
      console.log(
        '  the stored helper account no longer signs in: making a new one',
      );
    }
  }
  creds = await createHelper(page, helperPage, rec);
  await signIn(helperPage, rec, creds);
  return creds;
}

const notification = (page: Page, pattern: RegExp) =>
  main(page)
    .locator('[class*=notification-group], .notification, article', {
      hasText: pattern,
    })
    .first();

async function waitForNotification(page: Page, pattern: RegExp, what: string) {
  for (let attempt = 0; attempt < 4; attempt += 1) {
    await go(page, '/notifications');
    // The tab last chosen (Mentions, say) is a saved setting: show them all.
    await main(page).getByRole('button', { name: /^all$/i }).click();
    if (
      await notification(page, pattern)
        .isVisible({ timeout: 4000 })
        .catch(() => false)
    )
      return;
    await page.waitForTimeout(1500);
  }
  throw new Error(`no notification of ${what}`);
}

export async function socialPass(browser: Browser, page: Page, rec: Recorder) {
  console.log('— social');
  await rec.pace();
  const helperContext = await newContext(browser);
  await helperContext.addInitScript(CSP_PROBE);
  const other = await helperContext.newPage();
  rec.attach(other);
  await page.goto(url('/home'));
  await settle(page, 1000);
  const me = await session(page);

  let helper;
  try {
    helper = await helperSession(page, other, rec);
  } catch (error) {
    rec.fail(
      'setup',
      `the second account could not be made or signed in: ${(error instanceof Error ? error.message : String(error)).split('\n', 1)[0]}`,
    );
    await helperContext.close();
    return { done: false };
  }
  console.log(`  second account @${helper.username}`);
  await other.goto(url('/home'));
  await settle(other, 1000);
  const them = await session(other);
  await api(other, 'PATCH', '/api/v1/accounts/update_credentials', {
    display_name: HELPER_NAME,
    locked: false,
  });
  // Leftovers of an interrupted run.
  await api(other, 'POST', `/api/v1/accounts/${me.id}/unblock`);
  await api(page, 'POST', `/api/v1/accounts/${them.id}/unblock`);
  await api(page, 'POST', `/api/v1/accounts/${them.id}/unmute`);

  const name = new RegExp(`${HELPER_NAME}|@?${helper.username}`, 'i');
  const mine = `${RUN} social`;

  const both = { also: [other] };
  try {
    await act(
      page,
      rec,
      'a follow from another account is notified',
      async () => {
        await api(other, 'POST', `/api/v1/accounts/${me.id}/unfollow`);
        await go(other, `/@${me.username}`);
        await expectCall(other, 'POST', /\/follow$/, () =>
          main(other)
            .getByRole('button', { name: /^follow( back)?$/i })
            .first()
            .click(),
        );
        await waitForNotification(
          page,
          new RegExp(`${name.source}[\\s\\S]*followed you`, 'i'),
          'the follow',
        );
      },
      both,
    );

    await act(
      page,
      rec,
      'a mention is notified, listed under Mentions and can be answered',
      async () => {
        await go(other, '/home');
        await publishPost(other, `@${me.username} ${RUN} mention`);
        const mention = main(page)
          .locator('article', { hasText: `${RUN} mention` })
          .first();
        for (let i = 0; i < 4; i += 1) {
          await go(page, '/notifications');
          await main(page)
            .getByRole('button', { name: /^mentions$/i })
            .click();
          if (await mention.isVisible({ timeout: 3000 }).catch(() => false))
            break;
        }
        await mention.waitFor({ timeout: 3000 });
        await mention.getByRole('button', { name: /^reply$/i }).click();
        await page.locator('#composer-text').waitFor({ timeout: 10000 });
        await page.locator('#composer-text').fill(`${RUN} answer`);
        const response = await expectCall(
          page,
          'POST',
          /^\/api\/v1\/statuses$/,
          () => publish(page).click(),
        );
        if (!(await response.json()).in_reply_to_id)
          throw new Error('the answer was not a reply');
      },
      both,
    );

    await act(
      page,
      rec,
      'likes, boosts and quotes from another account are notified',
      async () => {
        await publishPost(page, mine);
        await go(other, `/@${me.username}`);
        const theirView = post(other, mine);
        await theirView.waitFor({ timeout: 10000 });
        await expectCall(other, 'POST', /\/favourite$/, () =>
          theirView.getByRole('button', { name: /^like$/i }).click(),
        );
        await expectCall(other, 'POST', /\/reblog$/, async () => {
          await theirView
            .getByRole('button', { name: /boost/i })
            .first()
            .click();
          await menuItem(other, /^boost$/i).click();
          await confirmIfAsked(other, /^boost$/i);
        });
        await theirView.getByRole('button', { name: /boost/i }).first().click();
        await menuItem(other, /^quote$/i).click();
        await other.locator('#composer-text').waitFor({ timeout: 10000 });
        await other.locator('#composer-text').fill(`${RUN} quoting you`);
        await expectCall(other, 'POST', /^\/api\/v1\/statuses$/, () =>
          publish(other).click(),
        );
        // Each tied to this run's post, so an older notification cannot stand in for it.
        await waitForNotification(
          page,
          new RegExp(`(favou?rited|liked)[\\s\\S]*${mine}`, 'i'),
          'the like',
        );
        await waitForNotification(
          page,
          new RegExp(`boosted[\\s\\S]*${mine}`, 'i'),
          'the boost',
        );
        await waitForNotification(
          page,
          new RegExp(`quoted[\\s\\S]*${RUN} quoting you`, 'i'),
          'the quote',
        );
      },
      both,
    );

    await act(
      page,
      rec,
      'polls take votes from the other account',
      async () => {
        const posted = await publishPost(
          page,
          `${RUN} their vote`,
          async () => {
            await composer(page)
              .getByRole('button', { name: /add a poll/i })
              .click();
            const options = composer(page).locator(
              'input[type=text]:not([placeholder*="warning"])',
            );
            await options.nth(1).waitFor({ timeout: 5000 });
            await options.nth(0).fill('red');
            await options.nth(1).fill('blue');
          },
        );
        await go(other, `/@${me.username}/${posted.id}`);
        const poll = post(other, `${RUN} their vote`);
        await poll.getByText('blue', { exact: true }).first().click();
        await expectCall(other, 'POST', /^\/api\/v1\/polls\/\d+\/votes$/, () =>
          poll.getByRole('button', { name: /^vote$/i }).click(),
        );
        await go(page, `/@${me.username}/${posted.id}`);
        await post(page, `${RUN} their vote`)
          .getByText(/1 (person|vote)/i)
          .first()
          .waitFor({ timeout: 10000 });
      },
      both,
    );

    await act(
      page,
      rec,
      'polls of the other account take your vote',
      async () => {
        const posted = await publishPost(
          other,
          `${RUN} your vote`,
          async () => {
            await composer(other)
              .getByRole('button', { name: /add a poll/i })
              .click();
            const options = composer(other).locator(
              'input[type=text]:not([placeholder*="warning"])',
            );
            await options.nth(1).waitFor({ timeout: 5000 });
            await options.nth(0).fill('cats');
            await options.nth(1).fill('dogs');
          },
        );
        await go(page, `/@${helper.username}/${posted.id}`);
        const poll = post(page, `${RUN} your vote`);
        await poll.getByText('cats', { exact: true }).first().click();
        await expectCall(page, 'POST', /^\/api\/v1\/polls\/\d+\/votes$/, () =>
          poll.getByRole('button', { name: /^vote$/i }).click(),
        );
        await poll
          .getByText(/1 (person|vote)/i)
          .first()
          .waitFor({ timeout: 10000 });
      },
      both,
    );

    // The default policy filters private mentions from people you do not follow: upstream adds the
    // conversation only once the request is accepted (UnfilterNotificationsWorker). Accepting lets
    // that sender through from then on (NotificationPermission, NotifyService#override_for_sender?),
    // and nothing takes that back, so after a first run the message arrives straight away.
    await act(
      page,
      rec,
      'a private message from someone you do not follow is a request until accepted, then a conversation',
      async () => {
        await api(page, 'POST', `/api/v1/accounts/${them.id}/unfollow`);
        await go(other, '/home');
        await openComposer(other);
        await other
          .locator('#composer-text')
          .fill(`@${me.username} ${RUN} private`);
        // Since 5.0 a private message is made from the visibility menu.
        await composer(other)
          .getByRole('button', { name: /^(public|followers)/i })
          .first()
          .click();
        await menuItem(other, /convert to private message/i).click();
        const response = await expectCall(
          other,
          'POST',
          /^\/api\/v1\/statuses$/,
          () => publish(other).click(),
        );
        if ((await response.json()).visibility !== 'direct')
          throw new Error('the post was not a private mention');
        const request = main(page)
          .locator('.notification-request', { hasText: name })
          .first();
        const conversation = main(page)
          .locator('article, [class*=conversation]', {
            hasText: `${RUN} private`,
          })
          .first();
        let filtered = false;
        for (let i = 0; i < 4; i += 1) {
          await go(page, '/notifications/requests');
          filtered = await request
            .isVisible({ timeout: 3000 })
            .catch(() => false);
          if (filtered) break;
          await go(page, '/conversations');
          if (
            await conversation.isVisible({ timeout: 3000 }).catch(() => false)
          )
            break;
        }
        if (filtered) {
          // The row offers Dismiss; Accept is on the request's own page, beside what it holds.
          await request.locator('.notification-request__link').click();
          await main(page)
            .getByText(`${RUN} private`)
            .first()
            .waitFor({ timeout: 10000 });
          await expectCall(
            page,
            'POST',
            /^\/api\/v1\/notifications\/requests\/\d+\/accept$/,
            () =>
              main(page)
                .getByRole('button', { name: /^accept$/i })
                .first()
                .click(),
          );
          await go(page, '/conversations');
        }
        console.log(
          `    (${filtered ? 'filtered as a request, then accepted' : 'let through: a request from this account was accepted before'})`,
        );
        for (
          let i = 0;
          i < 4 &&
          !(await conversation.isVisible({ timeout: 3000 }).catch(() => false));
          i += 1
        )
          await go(page, '/conversations');
        await conversation.waitFor({ timeout: 3000 });
        await conversation
          .getByRole('button', { name: /^reply$/i })
          .first()
          .click();
        await page.locator('#composer-text').waitFor({ timeout: 10000 });
        await page.locator('#composer-text').fill(`${RUN} private answer`);
        const answer = await expectCall(
          page,
          'POST',
          /^\/api\/v1\/statuses$/,
          () => publish(page).click(),
        );
        if ((await answer.json()).visibility !== 'direct')
          throw new Error('the answer to a private mention was not private');
      },
      both,
    );

    await act(
      page,
      rec,
      'a follow request to a locked account is accepted',
      async () => {
        await api(page, 'POST', `/api/v1/accounts/${them.id}/unfollow`);
        await api(other, 'PATCH', '/api/v1/accounts/update_credentials', {
          locked: true,
        });
        await go(page, `/@${helper.username}`);
        await expectCall(page, 'POST', /\/follow$/, () =>
          main(page)
            .getByRole('button', { name: /^request to follow$/i })
            .first()
            .click(),
        );
        await main(page)
          .getByRole('button', { name: /cancel|requested|withdraw|pending/i })
          .first()
          .waitFor({ timeout: 5000 });
        await go(other, '/follow_requests');
        const request = main(other)
          .locator('[class*=account]', { hasText: me.username })
          .first();
        await request.waitFor({ timeout: 10000 });
        await expectCall(
          other,
          'POST',
          /\/follow_requests\/\d+\/authorize$/,
          () =>
            request
              .getByRole('button', { name: /authori[sz]e|accept|approve/i })
              .first()
              .click(),
        );
        // The web app keeps a relationship it has loaded; a fresh load shows the accepted follow.
        await page.goto(url(`/@${helper.username}`));
        await settle(page, 800);
        await main(page)
          .getByRole('button', { name: /unfollow|following/i })
          .first()
          .waitFor({ timeout: 10000 });
      },
      both,
    );

    await act(
      page,
      rec,
      'an edit of a boosted post is notified',
      async () => {
        await api(other, 'PATCH', '/api/v1/accounts/update_credentials', {
          locked: false,
        });
        const theirs = await publishPost(other, `${RUN} to be edited`);
        await go(page, `/@${helper.username}/${theirs.id}`);
        await expectCall(page, 'POST', /\/reblog$/, async () => {
          await post(page, `${RUN} to be edited`)
            .getByRole('button', { name: /boost/i })
            .first()
            .click();
          await menuItem(page, /^boost$/i).click();
          await confirmIfAsked(page, /^boost$/i);
        });
        await go(other, `/@${helper.username}/${theirs.id}`);
        await post(other, `${RUN} to be edited`)
          .getByRole('button', { name: /^more$/i })
          .click();
        await menuItem(other, /^edit$/i).click();
        await other.locator('#composer-text').waitFor({ timeout: 10000 });
        await other
          .locator('#composer-text')
          .fill(`${RUN} to be edited, edited`);
        await expectCall(other, 'PUT', /^\/api\/v1\/statuses\/\d+$/, () =>
          publish(other).click(),
        );
        await waitForNotification(
          page,
          new RegExp(`edited[\\s\\S]*${RUN} to be edited`, 'i'),
          'the edit',
        );
      },
      both,
    );

    await act(
      page,
      rec,
      'a feed with the other account shows their posts',
      async () => {
        await go(page, '/lists/new');
        await main(page)
          .getByRole('textbox', { name: /feed name/i })
          .fill(`${RUN} people`);
        const created = await expectCall(
          page,
          'POST',
          /^\/api\/v1\/lists$/,
          () =>
            main(page)
              .getByRole('button', { name: /^create$/i })
              .click(),
        );
        const list = await created.json();
        try {
          await go(page, `/lists/${list.id}/members`);
          const search = main(page)
            .getByRole('combobox')
            .or(main(page).getByRole('searchbox'))
            .or(main(page).getByRole('textbox'))
            .first();
          await search.fill(helper.username);
          await settle(page, 800);
          await expectCall(
            page,
            'POST',
            new RegExp(`^/api/v1/lists/${list.id}/accounts$`),
            async () => {
              await main(page)
                .locator('[class*=account]', { hasText: helper.username })
                .getByRole('button', { name: /^add/i })
                .first()
                .click();
              // Only people you follow go in a feed; upstream offers to follow first.
              await confirmIfAsked(page, /^follow and add/i);
            },
          );
          await go(page, `/lists/${list.id}`);
          await main(page)
            .locator('article', { hasText: RUN })
            .first()
            .waitFor({ timeout: 10000 });
        } finally {
          await api(page, 'DELETE', `/api/v1/lists/${list.id}`);
        }
      },
      both,
    );

    await act(
      page,
      rec,
      'a hover card shows the other account',
      async () => {
        await go(page, `/@${helper.username}/with_replies`);
        const author = main(page)
          .locator(`[data-hover-card-account="${them.id}"]`)
          .first();
        await author.hover();
        const card = page.locator('.hover-card').first();
        await card.waitFor({ timeout: 5000 });
        if (
          !(await card
            .getByText(name)
            .first()
            .isVisible()
            .catch(() => false))
        )
          throw new Error('the hover card does not name the account');
      },
      both,
    );
  } finally {
    await go(other, '/home').catch(() => {});
    await tidyUp(other, rec, 'social', 'posts by the other account');
    await api(other, 'POST', `/api/v1/accounts/${me.id}/unfollow`).catch(
      () => {},
    );
    await api(page, 'POST', `/api/v1/accounts/${them.id}/unfollow`).catch(
      () => {},
    );
    await api(other, 'PATCH', '/api/v1/accounts/update_credentials', {
      locked: false,
    }).catch(() => {});
    await page.goto(url('/home'));
    await settle(page, 800);
    await tidyUp(page, rec, 'social');
    await helperContext.close();
  }
  return { done: true, helper: helper.username };
}
