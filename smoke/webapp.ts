// The web app pass: what people do in the web interface, through its own buttons, found by the
// names a screen reader would read. Each action must send its API request and every request
// must succeed.
import { join } from 'node:path';

import type { Page } from 'playwright';

import {
  act,
  composer,
  confirmIfAsked,
  dialogButton,
  expectCall,
  go,
  main,
  menuItem,
  OTHER,
  openComposer,
  post,
  postMenu,
  publish,
  publishPost,
  tidyUp,
} from './app.ts';
import { OUT, RUN, settle, url } from './lib.ts';
import type { Recorder } from './lib.ts';

export async function webappPass(page: Page, rec: Recorder) {
  console.log('— web app');
  const text = `${RUN} plain post`;
  await page.goto(url('/home'));
  await settle(page, 1500);

  await act(page, rec, 'service worker registers', async () => {
    const registered = await page.evaluate(async () => {
      if (!('serviceWorker' in navigator)) return 'unsupported';
      const reg = await Promise.race([
        navigator.serviceWorker.ready,
        new Promise((resolve) => setTimeout(() => resolve(null), 8000)),
      ]);
      return reg ? 'ok' : 'not registered';
    });
    if (registered !== 'ok') throw new Error(`service worker: ${registered}`);
  });

  await act(page, rec, 'publish a post', async () => {
    await publishPost(page, text);
    await go(page, '/home');
    await post(page, text).waitFor({ timeout: 10000 });
  });
  await act(page, rec, 'like and unlike', async () => {
    await expectCall(page, 'POST', /\/favourite$/, () =>
      post(page, text)
        .getByRole('button', { name: /^like$/i })
        .click(),
    );
    await expectCall(page, 'POST', /\/unfavourite$/, () =>
      post(page, text)
        .getByRole('button', { name: /^unlike$/i })
        .click(),
    );
  });
  await act(page, rec, 'boost and undo', async () => {
    await expectCall(page, 'POST', /\/reblog$/, async () => {
      await post(page, text)
        .getByRole('button', { name: /boost/i })
        .first()
        .click();
      await menuItem(page, /^boost$/i).click();
      await confirmIfAsked(page, /^boost$/i);
    });
    await settle(page, 300);
    await expectCall(page, 'POST', /\/unreblog$/, async () => {
      await post(page, text)
        .getByRole('button', { name: /boost/i })
        .first()
        .click();
      const undo = menuItem(page, /undo|unboost|remove boost/i);
      if (await undo.isVisible({ timeout: 1500 }).catch(() => false))
        await undo.click();
    });
  });
  await act(page, rec, 'save and unsave', async () => {
    await expectCall(page, 'POST', /\/bookmark$/, () =>
      post(page, text)
        .getByRole('button', { name: /^save post$/i })
        .click(),
    );
    await expectCall(page, 'POST', /\/unbookmark$/, () =>
      post(page, text).getByRole('button', { name: /save/i }).click(),
    );
  });
  await act(page, rec, 'pin and unpin', async () => {
    await expectCall(page, 'POST', /\/pin$/, () =>
      postMenu(page, text, /^pin on profile$/i),
    );
    await settle(page, 800);
    await expectCall(page, 'POST', /\/unpin$/, () =>
      postMenu(page, text, /unpin/i),
    );
  });
  await act(page, rec, 'reply', async () => {
    await post(page, text)
      .getByRole('button', { name: /^reply$/i })
      .click();
    await page.locator('#composer-text').waitFor({ timeout: 10000 });
    await page.locator('#composer-text').fill(`${RUN} reply`);
    const response = await expectCall(
      page,
      'POST',
      /^\/api\/v1\/statuses$/,
      () => publish(page).click(),
    );
    if (!(await response.json()).in_reply_to_id)
      throw new Error('the reply came back without in_reply_to_id');
  });
  await act(page, rec, 'quote', async () => {
    await post(page, text)
      .getByRole('button', { name: /boost/i })
      .first()
      .click();
    await menuItem(page, /^quote$/i).click();
    await page.locator('#composer-text').waitFor({ timeout: 10000 });
    await page.locator('#composer-text').fill(`${RUN} quote`);
    const response = await expectCall(
      page,
      'POST',
      /^\/api\/v1\/statuses$/,
      () => publish(page).click(),
    );
    if (!(await response.json()).quote)
      throw new Error('the quote post came back without its quote');
  });
  await act(page, rec, 'edit', async () => {
    await postMenu(page, text, /^edit$/i);
    await page.locator('#composer-text').waitFor({ timeout: 10000 });
    await page.locator('#composer-text').fill(`${text} edited`);
    await expectCall(page, 'PUT', /^\/api\/v1\/statuses\/\d+$/, () =>
      publish(page).click(),
    );
    await post(page, `${text} edited`).waitFor({ timeout: 10000 });
  });
  await act(page, rec, 'publish a poll', async () => {
    // Tagged, so the signed-out pass has a hashtag page and feed to check.
    await publishPost(page, `${RUN} poll #${RUN}`, async () => {
      await composer(page)
        .getByRole('button', { name: /add a poll/i })
        .click();
      const options = composer(page).locator(
        'input[type=text]:not([placeholder*="warning"])',
      );
      await options.nth(1).waitFor({ timeout: 5000 });
      await options.nth(0).fill('yes');
      await options.nth(1).fill('no');
    });
    await go(page, '/home');
    const poll = post(page, `${RUN} poll`);
    await poll.waitFor({ timeout: 10000 });
    // Upstream's Poll#voted? is true for the poll's author, so the author sees results, not
    // choices; voting is checked on another account's poll when there is one.
    for (const option of ['yes', 'no'])
      await poll
        .getByText(option, { exact: true })
        .first()
        .waitFor({ timeout: 5000 });
    await expectCall(page, 'GET', /^\/api\/v1\/polls\/\d+$/, () =>
      poll
        .getByRole('button', { name: /^refresh$/i })
        .or(poll.getByText(/^refresh$/i))
        .first()
        .click(),
    );
  });
  await act(page, rec, 'publish with an image', async () => {
    await openComposer(page);
    await page.locator('#composer-text').fill(`${RUN} media`);
    await expectCall(page, 'POST', /^\/api\/v2\/media$/, () =>
      composer(page)
        .locator('input[type=file]')
        .setInputFiles(join(OUT, 'emoji.png')),
    );
    await settle(page, 500);
    await composer(page)
      .getByRole('button', { name: /\balt\b/i })
      .first()
      .click();
    await page
      .getByRole('textbox', { name: /describe this/i })
      .or(page.getByPlaceholder(/describe this/i))
      .first()
      .fill(`${RUN} alt`);
    await dialogButton(page, /^done$/i).click();
    await expectCall(page, 'POST', /^\/api\/v1\/statuses$/, () =>
      publish(page).click(),
    );
  });
  await act(page, rec, 'publish with a content warning', async () => {
    await publishPost(page, `${RUN} hidden`, async () => {
      await composer(page)
        .getByPlaceholder(/content warning/i)
        .fill(`${RUN} cw`);
    });
  });
  await act(page, rec, 'delete a post', async () => {
    await go(page, '/home');
    await post(page, `${RUN} media`).waitFor({ timeout: 10000 });
    await expectCall(page, 'DELETE', /^\/api\/v1\/statuses\/\d+$/, async () => {
      await postMenu(page, `${RUN} media`, /^delete$/i);
      await confirmIfAsked(page, /^delete$/i);
    });
  });

  await act(page, rec, 'search', async () => {
    await page
      .getByRole('button', { name: /^search$/i })
      .first()
      .click();
    const input = page.getByRole('textbox', { name: /search/i }).first();
    await input.fill(RUN);
    await expectCall(page, 'GET', /^\/api\/v2\/search$/, () =>
      input.press('Enter'),
    );
  });

  // An earlier, interrupted run may have left the account blocked or muted.
  await go(page, `/@${OTHER}`);
  for (const undo of ['unblock', 'unmute']) {
    const button = main(page)
      .getByRole('button', { name: new RegExp(`^${undo}$`, 'i') })
      .first();
    if (await button.isVisible().catch(() => false)) {
      await button.click();
      await confirmIfAsked(page, new RegExp(`^${undo}`, 'i'));
      await settle(page, 500);
    }
  }

  await act(page, rec, `follow and unfollow @${OTHER}`, async () => {
    await go(page, `/@${OTHER}`);
    await expectCall(page, 'POST', /\/follow$/, () =>
      main(page)
        .getByRole('button', { name: /^follow( back)?$/i })
        .first()
        .click(),
    );
    await settle(page, 300);
    await expectCall(page, 'POST', /\/unfollow$/, async () => {
      await main(page)
        .getByRole('button', { name: /unfollow|following/i })
        .first()
        .click();
      await confirmIfAsked(page, /unfollow/i);
    });
  });
  for (const [verb, undo] of [
    ['mute', 'unmute'],
    ['block', 'unblock'],
  ]) {
    await act(page, rec, `${verb} and ${undo} @${OTHER}`, async () => {
      await go(page, `/@${OTHER}`);
      await expectCall(page, 'POST', new RegExp(`/${verb}$`), async () => {
        await main(page)
          .getByRole('button', { name: /more account options/i })
          .click();
        await menuItem(page, new RegExp(`^${verb} account`, 'i')).click();
        await confirmIfAsked(page, new RegExp(`^${verb}`, 'i'));
      });
      await settle(page, 300);
      await expectCall(page, 'POST', new RegExp(`/${undo}$`), async () => {
        const button = main(page)
          .getByRole('button', { name: new RegExp(`^${undo}`, 'i') })
          .first();
        if (await button.isVisible({ timeout: 1500 }).catch(() => false)) {
          await button.click();
          return confirmIfAsked(page, new RegExp(`^${undo}`, 'i'));
        }
        await main(page)
          .getByRole('button', { name: /more account options/i })
          .click();
        await menuItem(page, new RegExp(`^${undo}`, 'i')).click();
      });
    });
  }
  await act(page, rec, `report @${OTHER}`, async () => {
    await go(page, `/@${OTHER}`);
    await main(page)
      .getByRole('button', { name: /more account options/i })
      .click();
    await menuItem(page, /^report account/i).click();
    const dialog = page.getByRole('dialog').last();
    await dialog
      .getByText(/something else|other/i)
      .first()
      .click();
    for (let i = 0; i < 6; i += 1) {
      const submit = dialog.getByRole('button', { name: /submit/i }).first();
      if (await submit.isVisible({ timeout: 800 }).catch(() => false)) {
        await expectCall(page, 'POST', /^\/api\/v1\/reports$/, () =>
          submit.click(),
        );
        break;
      }
      await dialog
        .getByRole('button', { name: /^(next|continue)$/i })
        .first()
        .click();
    }
    await confirmIfAsked(page, /^(done|close)$/i);
  });

  await act(page, rec, 'follow and unfollow a hashtag', async () => {
    await go(page, `/tags/${RUN}`);
    await expectCall(page, 'POST', /\/tags\/[^/]+\/follow$/, () =>
      main(page)
        .getByRole('button', { name: /^follow/i })
        .first()
        .click(),
    );
    await settle(page, 300);
    await expectCall(page, 'POST', /\/tags\/[^/]+\/unfollow$/, async () => {
      await main(page)
        .getByRole('button', { name: /hashtag options/i })
        .click();
      await menuItem(page, /^unfollow/i).click();
    });
  });
  await act(page, rec, 'edit the profile', async () => {
    await go(page, '/profile/edit');
    const profileCall = /^\/api\/v1\/(accounts\/update_credentials|profile)$/;
    const setName = async (value: string) => {
      await main(page)
        .getByRole('button', { name: /(add|edit) display name/i })
        .first()
        .click();
      const box = page.getByRole('dialog').last().getByRole('textbox').first();
      const before = await box.inputValue();
      await box.fill(value);
      await expectCall(page, 'PATCH', profileCall, () =>
        dialogButton(page, /^(save|done|apply|update)$/i).click(),
      );
      return before;
    };
    const original = await setName(`${RUN} name`);
    await settle(page, 300);
    await setName(original);
  });
  await act(page, rec, 'feature and unfeature a hashtag', async () => {
    await go(page, '/profile/featured_tags');
    const input = main(page).getByRole('combobox', { name: /hashtag/i });
    await input.fill(RUN);
    await expectCall(page, 'POST', /^\/api\/v1\/featured_tags$/, () =>
      input.press('Enter'),
    );
    await settle(page, 500);
    await expectCall(
      page,
      'DELETE',
      /^\/api\/v1\/featured_tags\/\d+$/,
      async () => {
        await main(page)
          .getByRole('button', {
            name: new RegExp(`remove|delete|${RUN}`, 'i'),
          })
          .last()
          .click();
        await confirmIfAsked(page, /remove|delete|confirm/i);
      },
    );
  });
  await act(page, rec, 'create and delete a feed', async () => {
    await go(page, '/lists/new');
    await main(page)
      .getByRole('textbox', { name: /feed name/i })
      .fill(`${RUN} feed`);
    const created = await expectCall(page, 'POST', /^\/api\/v1\/lists$/, () =>
      main(page)
        .getByRole('button', { name: /^create$/i })
        .click(),
    );
    const id = (await created.json()).id;
    await go(page, `/lists/${id}`);
    await expectCall(
      page,
      'DELETE',
      new RegExp(`^/api/v1/lists/${id}$`),
      async () => {
        await main(page)
          .getByRole('button', { name: /options|more|menu/i })
          .first()
          .click();
        await menuItem(page, /delete/i).click();
        await confirmIfAsked(page, /delete/i);
      },
    );
  });

  const feeds: [name: string, path: string, api: RegExp][] = [
    ['notifications', '/notifications', /^\/api\/v2\/notifications/],
    ['messages', '/conversations', /^\/api\/v1\/conversations/],
    ['saved posts', '/bookmarks', /^\/api\/v1\/bookmarks/],
    ['explore', '/explore', /^\/api\/v1\/trends\//],
    ['public feeds', '/public/local', /^\/api\/v1\/timelines\/public/],
  ];
  for (const [name, path, api] of feeds) {
    await act(page, rec, `open ${name}`, async () => {
      await expectCall(page, 'GET', api, () => go(page, path));
    });
  }

  await page.goto(url('/home'));
  await settle(page, 1000);
  await tidyUp(page, rec, 'web app');
  return { done: true };
}
