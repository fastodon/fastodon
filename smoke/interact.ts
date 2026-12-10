// The interaction pass: the keyboard shortcuts, keyboard use of menus, toasts, reordering media
// by dragging with the keyboard, and the announcements carousel. Each check drives the real app
// and looks at where focus went, what the page shows and which API calls were sent.
import type { Page } from 'playwright';

import {
  act,
  blur,
  composer,
  confirmIfAsked,
  dialogButton,
  discardDraft,
  expectCall,
  focused,
  go,
  main,
  openComposer,
  post,
  publish,
  publishPost,
  session,
  tidyUp,
} from './app.ts';
import type { ApiJson, Name } from './app.ts';
import { png, RUN, settle, url } from './lib.ts';
import type { Recorder } from './lib.ts';

const toast = (page: Page, text: Name) =>
  page.locator('.notification-bar', { hasText: text }).first();

/** Presses `keys` in turn with nothing focused but the page, as someone reading would. */
async function press(page: Page, ...keys: string[]) {
  for (const key of keys) {
    await page.keyboard.press(key);
    await page.waitForTimeout(150);
  }
  await settle(page, 300);
}

async function focusPost(page: Page, text: Name) {
  const target = post(page, text);
  await target.waitFor({ timeout: 10000 });
  await target.locator('article.focusable').first().focus();
  const where = await focused(page);
  if (!where.post) throw new Error(`could not focus the post "${text}"`);
  return where.post;
}

const path = (page: Page) => new URL(page.url()).pathname;

async function expectPath(page: Page, pattern: RegExp, what: string) {
  for (let i = 0; i < 20 && !pattern.test(path(page)); i += 1)
    await page.waitForTimeout(150);
  if (!pattern.test(path(page)))
    throw new Error(
      `${what}: landed on ${path(page)}, expected ${pattern.source}`,
    );
}

export async function interactPass(page: Page, rec: Recorder) {
  console.log('— interactions');
  await page.context().grantPermissions(['clipboard-read', 'clipboard-write'], {
    origin: new URL(url('/')).origin,
  });
  await page.goto(url('/home'));
  await settle(page, 1500);
  const me = await session(page);
  const text = `${RUN} keys`;
  const hidden = `${RUN} keys behind a warning`;

  await act(page, rec, 'set up posts for the keyboard', async () => {
    await publishPost(page, text);
    await publishPost(page, hidden, () =>
      composer(page)
        .getByPlaceholder(/content warning/i)
        .fill(`${RUN} keys warning`),
    );
    await go(page, '/home');
    await post(page, text).waitFor({ timeout: 10000 });
  });

  await act(page, rec, 'shortcuts j and k move between posts', async () => {
    await go(page, '/home');
    await blur(page);
    await press(page, 'j');
    const first = (await focused(page)).post;
    await press(page, 'j');
    const second = (await focused(page)).post;
    await press(page, 'k');
    const back = (await focused(page)).post;
    if (!first || !second || first === second || back !== first) {
      throw new Error(
        `focus went ${first} → ${second} → ${back}; expected two different posts and back`,
      );
    }
  });

  await act(
    page,
    rec,
    'shortcuts f and b like and boost the focused post',
    async () => {
      await focusPost(page, text);
      await expectCall(page, 'POST', /\/favourite$/, () => press(page, 'f'));
      await expectCall(page, 'POST', /\/unfavourite$/, () => press(page, 'f'));
      await focusPost(page, text);
      await expectCall(page, 'POST', /\/reblog$/, async () => {
        await press(page, 'b');
        await confirmIfAsked(page, /^boost$/i);
      });
      await focusPost(page, text);
      await expectCall(page, 'POST', /\/unreblog$/, async () => {
        await press(page, 'b');
        await confirmIfAsked(page, /boost|undo/i);
      });
    },
  );

  await act(
    page,
    rec,
    'shortcut x shows and hides a content warning',
    async () => {
      // The hidden text stays in the page, drawn as a blurred bar; the toggle says which way it is.
      const show = post(page, hidden)
        .getByRole('button', { name: /^show/i })
        .first();
      const hide = post(page, hidden)
        .getByRole('button', { name: /^hide/i })
        .first();
      await show.waitFor({ timeout: 5000 });
      await focusPost(page, hidden);
      await press(page, 'x');
      await hide.waitFor({ timeout: 3000 });
      await focusPost(page, hidden);
      await press(page, 'x');
      await show.waitFor({ timeout: 3000 });
    },
  );

  await act(page, rec, 'shortcut r replies to the focused post', async () => {
    await focusPost(page, text);
    await press(page, 'r');
    const where = await focused(page);
    if (where.id !== 'composer-text')
      throw new Error(
        `focus went to ${where.tag}#${where.id}, not the composer`,
      );
    if (
      !(await composer(page)
        .getByText(text)
        .first()
        .isVisible()
        .catch(() => false))
    ) {
      throw new Error('the composer does not show the post being replied to');
    }
    await discardDraft(page);
  });

  await act(
    page,
    rec,
    'shortcuts o, p and backspace open the post, the profile and go back',
    async () => {
      await go(page, '/home');
      const id = await focusPost(page, text);
      await press(page, 'o');
      await expectPath(page, new RegExp(`/${id}$`), 'o');
      await blur(page);
      await press(page, 'Backspace');
      await expectPath(page, /^\/home$/, 'backspace');
      await focusPost(page, text);
      await press(page, 'p');
      await expectPath(page, new RegExp(`^/@${me.username}$`), 'p');
    },
  );

  await act(page, rec, 'shortcut sequences go to each column', async () => {
    const targets: [key: string, path: RegExp][] = [
      ['h', /^\/home$/],
      ['n', /^\/notifications$/],
      ['e', /^\/explore/],
      ['l', /^\/public\/local$/],
      ['t', /^\/public$/],
      ['d', /^\/conversations$/],
      ['f', /^\/favourites$/],
      ['u', new RegExp(`^/@${me.username}$`)],
      ['b', /^\/blocks$/],
      ['m', /^\/mutes$/],
      ['r', /^\/follow_requests$/],
      // In the single-column layout upstream redirects /getting-started to the home feed.
      ['s', /^\/(home|getting-started)$/],
    ];
    for (const [key, target] of targets) {
      await blur(page);
      await press(page, 'g', key);
      await expectPath(page, target, `g ${key}`);
    }
    await blur(page);
    await press(page, '?');
    await expectPath(page, /^\/keyboard-shortcuts$/, '?');
  });

  await act(
    page,
    rec,
    'shortcuts n and s focus the composer and search',
    async () => {
      await go(page, '/home');
      await blur(page);
      await press(page, 'n');
      if ((await focused(page)).id !== 'composer-text')
        throw new Error('n did not focus the composer');
      await discardDraft(page);
      await blur(page);
      await press(page, 's');
      const where = await focused(page);
      if (
        where.tag !== 'input' ||
        !/search/i.test(`${where.label} ${where.role} ${where.id}`)
      ) {
        // The search field names itself through its placeholder.
        const placeholder = await page.evaluate(
          () => document.activeElement?.getAttribute('placeholder') ?? '',
        );
        if (!/search/i.test(placeholder))
          throw new Error(
            `s focused ${where.tag}#${where.id}, not the search field`,
          );
      }
    },
  );

  await act(page, rec, 'menus work from the keyboard', async () => {
    await go(page, '/home');
    const more = post(page, text)
      .getByRole('button', { name: /^more$/i })
      .first();
    await more.focus();
    await press(page, 'Enter');
    const menu = page.getByRole('menu').last();
    await menu.waitFor({ timeout: 5000 });
    await press(page, 'ArrowDown');
    const first = await focused(page);
    await press(page, 'ArrowDown');
    const second = await focused(page);
    if (
      first.role !== 'menuitem' ||
      second.role !== 'menuitem' ||
      first.label === second.label
    ) {
      throw new Error(
        `arrow keys moved focus ${first.role}:"${first.label}" → ${second.role}:"${second.label}"; expected two menu items`,
      );
    }
    await press(page, 'Escape');
    await menu.waitFor({ state: 'hidden', timeout: 3000 });
    const back = await focused(page);
    if (!/^more$/i.test(back.label))
      throw new Error(
        `after Escape focus went to ${back.tag} "${back.label}", not back to the menu button`,
      );
  });

  await act(
    page,
    rec,
    'a menu item chosen with the keyboard runs and says so in a toast',
    async () => {
      const more = post(page, text)
        .getByRole('button', { name: /^more$/i })
        .first();
      await more.focus();
      await press(page, 'Enter');
      const menu = page.getByRole('menu').last();
      await menu.waitFor({ timeout: 5000 });
      const copy = menu.getByRole('menuitem', { name: /copy link/i }).first();
      await copy.focus();
      await press(page, 'Enter');
      const copied = toast(page, /copied/i);
      await copied.waitFor({ timeout: 5000 });
      const clipboard = await page
        .evaluate(() => navigator.clipboard.readText())
        .catch(() => '');
      if (!new RegExp(`/@${me.username}/\\d+$`).test(clipboard))
        throw new Error(
          `the clipboard holds "${clipboard}", not the post's link`,
        );
    },
  );

  await act(page, rec, 'toasts dismiss themselves', async () => {
    await go(page, '/home');
    await expectCall(page, 'DELETE', /^\/api\/v1\/statuses\/\d+$/, async () => {
      await post(page, hidden)
        .getByRole('button', { name: /^more$/i })
        .click();
      await page
        .getByRole('menu')
        .last()
        .getByRole('menuitem', { name: /^delete$/i })
        .click();
      await confirmIfAsked(page, /^delete$/i);
    });
    const deleted = toast(page, /deleted/i);
    await deleted.waitFor({ timeout: 5000 });
    await deleted.waitFor({ state: 'hidden', timeout: 15000 });
  });

  await act(
    page,
    rec,
    'images are reordered by dragging with the keyboard',
    async () => {
      const red = png(`${RUN}-red.png`, 64, 48, [[220, 40, 40]]);
      const blue = png(`${RUN}-blue.png`, 64, 48, [[40, 80, 220]]);
      await openComposer(page);
      await page.locator('#composer-text').fill(`${RUN} reordered`);
      const input = composer(page).locator('input[type=file]');
      const ids = [];
      for (const file of [red, blue]) {
        const response = await expectCall(
          page,
          'POST',
          /^\/api\/v2\/media$/,
          () => input.setInputFiles(file),
        );
        ids.push((await response.json()).id);
        await settle(page, 300);
      }
      await composer(page)
        .getByRole('button', { name: /rearrange/i })
        .first()
        .click();
      const dialog = page.getByRole('dialog').last();
      // The list item takes the drag keys (dnd-kit marks it with aria-roledescription); the button
      // inside it only names the position.
      const handle = dialog.locator('[aria-roledescription]').first();
      await handle.focus();
      await press(page, 'Space', 'ArrowDown', 'Space');
      await dialogButton(page, /^save$/i).click();
      const response = await expectCall(
        page,
        'POST',
        /^\/api\/v1\/statuses$/,
        async () => {
          await publish(page).click();
          // Posting images without a description asks first.
          await confirmIfAsked(page, /post anyway|publish|post$/i);
        },
      );
      const order = ((await response.json()).media_attachments ?? []).map(
        (m: ApiJson) => m.id,
      );
      if (order.join() !== [ids[1], ids[0]].join())
        throw new Error(
          `posted in order ${order.join(', ')}; uploaded ${ids.join(', ')} and swapped them`,
        );
    },
  );

  await act(
    page,
    rec,
    'the announcements carousel pages, marks read and takes reactions',
    async () => {
      const texts = [`${RUN} announcement one`, `${RUN} announcement two`];
      try {
        for (const announcement of texts)
          await createAnnouncement(page, announcement);
        // Since 5.0 announcements are shown above the notifications.
        await page.goto(url('/notifications'));
        await settle(page, 1500);
        const panel = main(page).locator('.announcements').first();
        await panel.waitFor({ timeout: 10000 });
        // Every slide sits in the track; the ones not shown are inert.
        const shown = async () =>
          panel
            .evaluate((node, texts) => {
              const current = [
                ...node.querySelectorAll<HTMLElement>(
                  '[aria-roledescription=slide]',
                ),
              ].find((slide) => !slide.inert);
              return texts.findIndex((t) => current?.textContent.includes(t));
            }, texts)
            .catch(() => -1);
        const before = await shown();
        if (before < 0) throw new Error('neither announcement is shown');
        await expectCall(
          page,
          'POST',
          /^\/api\/v1\/announcements\/\d+\/dismiss$/,
          () =>
            panel
              .getByRole('button', { name: /^(next|previous)$/i })
              .first()
              .click(),
        );
        await settle(page, 500);
        const after = await shown();
        if (after < 0 || after === before)
          throw new Error(
            `paging showed announcement ${after + 1} after ${before + 1}`,
          );
        await expectCall(
          page,
          'PUT',
          /^\/api\/v1\/announcements\/\d+\/reactions\//,
          async () => {
            await panel
              .locator('[aria-roledescription=slide]:not([inert])')
              .getByRole('button', { name: /insert emoji/i })
              .click();
            const picker = page
              .locator('[class*=emoji_picker__emojiRoot]')
              .last();
            await picker.waitFor({ timeout: 5000 });
            await picker
              .getByRole('searchbox')
              .or(picker.locator('input[type=search]'))
              .first()
              .fill('thumbs up');
            await settle(page, 300);
            await picker
              .getByRole('button', { name: /thumbs up|👍|:\+1:/i })
              .first()
              .click();
          },
        );
        await settle(page, 500);
        const reaction = panel
          .locator('.reactions-bar__item', { hasText: '👍' })
          .first();
        await reaction.waitFor({ timeout: 5000 });
        await expectCall(
          page,
          'DELETE',
          /^\/api\/v1\/announcements\/\d+\/reactions\//,
          () => reaction.click(),
        );
      } finally {
        await deleteAnnouncements(page, RUN);
      }
    },
  );

  await page.goto(url('/home'));
  await settle(page, 1000);
  await tidyUp(page, rec, 'interactions');
  return { done: true };
}

/** Creates an announcement through the admin form; with no schedule it is published at once. */
async function createAnnouncement(page: Page, text: string) {
  await page.goto(url('/admin/announcements/new'));
  await settle(page);
  await page.fill('#announcement_text', text);
  await Promise.all([
    page.waitForNavigation({ timeout: 20000 }).catch(() => {}),
    page.getByRole('button', { name: /create announcement/i }).click(),
  ]);
  await settle(page);
  const item = page
    .locator('.announcements-list__item', { hasText: text })
    .first();
  await item.waitFor({ timeout: 10000 });
  if (
    !(await item
      .getByRole('link', { name: /^unpublish$/i })
      .isVisible()
      .catch(() => false))
  )
    throw new Error(`"${text}" was not published`);
}

/** Deletes every announcement whose text contains `marker`, through the admin list. */
async function deleteAnnouncements(page: Page, marker: string) {
  for (let i = 0; i < 10; i += 1) {
    await page.goto(url('/admin/announcements'));
    await settle(page);
    const item = page
      .locator('.announcements-list__item', { hasText: marker })
      .first();
    if (!(await item.isVisible().catch(() => false))) return;
    await Promise.all([
      page.waitForNavigation({ timeout: 20000 }).catch(() => {}),
      item
        .getByRole('link', { name: /^delete$/i })
        .first()
        .click(),
    ]);
    await settle(page);
  }
}
