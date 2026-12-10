// The gallery pass: what Storybook did, on the real app with real data. It keeps a fixed set of
// posts and a profile, one for each way a post or an account can look, and makes any that are
// missing (they are kept between runs, found again by the `[gallery:key]` marker in their text).
// Each is opened, checked for what makes it that variant (the images load, the poll takes the
// right kind of answer, the warning hides the text, right-to-left text runs from the right…) and
// photographed in the light and the dark theme. The photographs are laid out in
// OUT/gallery/index.html, to be looked over after a change to the web app.
import { execFileSync } from 'node:child_process';
import { existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';

import type { Browser, Locator, Page } from 'playwright';

import { act, api, go, main, session } from './app.ts';
import type { ApiJson } from './app.ts';
import { CSP_PROBE, newContext, OUT, png, settle, url } from './lib.ts';
import type { Recorder, Rgb } from './lib.ts';
import { helperSession } from './social.ts';

/** A signed-in account, as the web app's initial state names it. */
type Account = Awaited<ReturnType<typeof session>>;
/** Which account writes a post: the signed-in one or the helper. */
type Who = 'me' | 'them';

/** What a fixture's `make` has to work with. */
interface MakeContext {
  page: Page;
  them: Account;
  /** The id of a fixture made before this one. */
  id: (key: string) => string | undefined;
  post: (body: Record<string, unknown>) => Promise<ApiJson>;
  /** Uploads a file and returns the attachment's id. */
  upload: (file: string, description: string) => Promise<string>;
}

interface Fixture {
  key: string;
  label: string;
  who?: Who;
  make: (c: MakeContext) => Promise<ApiJson>;
}

/** A fixture as fixtures.json keeps it. */
interface Saved {
  id: string;
  who: Who;
}

/** A fixture and the account that wrote it. */
type Made = Saved & { account: Account };

/** One variant in the gallery. */
interface Shot {
  key: string;
  label: string;
  path: string;
  files: string[];
  ok: boolean;
}

/** Checks what makes a variant that variant; throws when it is not. */
type Check = (
  page: Page,
  shown: Locator,
  context: { them: Account; status: ApiJson },
) => Promise<void>;

const DIR = join(OUT, 'gallery');
const INDEX = join(DIR, 'fixtures.json');
const EMOJI = 'smokegallery';
const marker = (key: string) => `[gallery:${key}]`;

const WEEK = 7 * 24 * 3600;

/** The posts. `who` is the account that writes it; `make` returns the post that is shown. */
const FIXTURES: Fixture[] = [
  {
    key: 'plain',
    label: 'Plain text',
    make: (c) => c.post({ status: `A plain post. ${marker('plain')}` }),
  },
  {
    key: 'rich',
    label: 'Mentions, hashtags, links and emoji',
    make: (c) =>
      c.post({
        status: `Mentions @${c.them.username}, tags #SmokeGallery and #Fixtures, links https://joinmastodon.org/about and emoji 🎉🐘 :${EMOJI}:\n\nA second paragraph, long enough to wrap over several lines of the column, so that line height, paragraph spacing and the shortened link are all on show. ${marker('rich')}`,
      }),
  },
  {
    key: 'rtl',
    label: 'Right-to-left text',
    make: (c) =>
      c.post({
        status: `مرحبا بالعالم! هذا منشور تجريبي مكتوب بالعربية ليظهر من اليمين إلى اليسار. ${marker('rtl')}`,
        language: 'ar',
      }),
  },
  {
    key: 'cw',
    label: 'Content warning',
    make: (c) =>
      c.post({
        status: `Hidden behind a warning. ${marker('cw')}`,
        spoiler_text: 'Gallery warning',
      }),
  },
  {
    key: 'image',
    label: 'One image with alt text',
    make: async (c) =>
      c.post({
        status: `One image. ${marker('image')}`,
        media_ids: [
          await c.upload(
            png('gallery-one.png', 800, 450, [
              [230, 80, 60],
              [250, 200, 80],
            ]),
            'Orange and yellow bands',
          ),
        ],
      }),
  },
  {
    key: 'four',
    label: 'Four images',
    make: async (c) => {
      const colors: Rgb[] = [
        [200, 40, 40],
        [40, 160, 60],
        [40, 80, 200],
        [220, 180, 40],
      ];
      const ids: string[] = [];
      for (const [i, color] of colors.entries())
        ids.push(
          await c.upload(
            png(`gallery-four-${i}.png`, 400, 300, [color, [255, 255, 255]]),
            `Image ${i + 1} of 4`,
          ),
        );
      return c.post({
        status: `Four images. ${marker('four')}`,
        media_ids: ids,
      });
    },
  },
  {
    key: 'sensitive',
    label: 'Sensitive media',
    make: async (c) =>
      c.post({
        status: `Sensitive media. ${marker('sensitive')}`,
        sensitive: true,
        media_ids: [
          await c.upload(
            png('gallery-sensitive.png', 600, 400, [
              [120, 40, 160],
              [40, 40, 40],
            ]),
            'Purple and black bands',
          ),
        ],
      }),
  },
  {
    key: 'video',
    label: 'Video',
    make: async (c) =>
      c.post({
        status: `A video. ${marker('video')}`,
        media_ids: [
          await c.upload(
            media('gallery.mp4', [
              '-f',
              'lavfi',
              '-i',
              'testsrc=duration=2:size=480x270:rate=15',
              '-pix_fmt',
              'yuv420p',
            ]),
            'A test pattern',
          ),
        ],
      }),
  },
  {
    key: 'audio',
    label: 'Audio',
    make: async (c) =>
      c.post({
        status: `A sound. ${marker('audio')}`,
        media_ids: [
          await c.upload(
            media('gallery.mp3', [
              '-f',
              'lavfi',
              '-i',
              'sine=frequency=440:duration=2',
            ]),
            'A two-second tone',
          ),
        ],
      }),
  },
  {
    key: 'gif',
    label: 'Animated GIF',
    make: async (c) =>
      c.post({
        status: `A GIF. ${marker('gif')}`,
        media_ids: [
          await c.upload(
            media('gallery.gif', [
              '-f',
              'lavfi',
              '-i',
              'testsrc=duration=1:size=240x135:rate=10',
            ]),
            'A moving test pattern',
          ),
        ],
      }),
  },
  // Open polls are the other account's: your own poll shows its results, as upstream's Poll#voted?
  // counts the author as having voted.
  {
    key: 'poll',
    who: 'them',
    label: 'Poll, one answer',
    make: (c) =>
      c.post({
        status: `Which one? ${marker('poll')}`,
        poll: { options: ['Tea', 'Coffee', 'Water'], expires_in: WEEK },
      }),
  },
  {
    key: 'poll-multiple',
    who: 'them',
    label: 'Poll, several answers',
    make: (c) =>
      c.post({
        status: `Which ones? ${marker('poll-multiple')}`,
        poll: {
          options: ['Red', 'Green', 'Blue', 'Yellow'],
          expires_in: WEEK,
          multiple: true,
        },
      }),
  },
  // Five minutes is the shortest a poll can run: the first run shows it open, later runs closed.
  {
    key: 'poll-closed',
    label: 'Poll, closed',
    make: (c) =>
      c.post({
        status: `Closed soon. ${marker('poll-closed')}`,
        poll: { options: ['Yes', 'No'], expires_in: 300 },
      }),
  },
  {
    key: 'quote',
    label: 'Quote',
    make: (c) =>
      c.post({
        status: `Quoting the plain post. ${marker('quote')}`,
        quoted_status_id: c.id('plain'),
      }),
  },
  {
    key: 'thread',
    label: 'Thread',
    make: async (c) => {
      const first = await c.post({
        status: `A thread, 1/3. ${marker('thread')}`,
      });
      const second = await c.post({
        status: `A thread, 2/3. ${marker('thread')}`,
        in_reply_to_id: first.id,
      });
      await c.post({
        status: `A thread, 3/3. ${marker('thread')}`,
        in_reply_to_id: second.id,
      });
      return second;
    },
  },
  {
    key: 'edited',
    label: 'Edited post',
    make: async (c) => {
      const status = await c.post({
        status: `Before the edit. ${marker('edited')}`,
      });
      return must(
        await api(c.page, 'PUT', `/api/v1/statuses/${status.id}`, {
          status: `After the edit. ${marker('edited')}`,
        }),
        'edit',
      );
    },
  },
  {
    key: 'unlisted',
    label: 'Quiet public',
    make: (c) =>
      c.post({
        status: `Quiet public. ${marker('unlisted')}`,
        visibility: 'unlisted',
      }),
  },
  {
    key: 'private',
    label: 'Followers only',
    make: (c) =>
      c.post({
        status: `Followers only. ${marker('private')}`,
        visibility: 'private',
      }),
  },
  {
    key: 'direct',
    label: 'Private mention',
    make: (c) =>
      c.post({
        status: `@${c.them.username} a private mention. ${marker('direct')}`,
        visibility: 'direct',
      }),
  },
  {
    key: 'theirs',
    who: 'them',
    label: 'Post by another account (boosted)',
    make: (c) => c.post({ status: `A post to boost. ${marker('theirs')}` }),
  },
];

function must(
  { status, json }: { status: number; json: ApiJson },
  what: string,
): ApiJson {
  if (status < 200 || status >= 300)
    throw new Error(`${what}: ${status} ${JSON.stringify(json).slice(0, 200)}`);
  return json;
}

/** Makes a media file with ffmpeg (once) and returns its path. */
function media(name: string, input: string[]) {
  const file = join(DIR, name);
  if (!existsSync(file))
    execFileSync('ffmpeg', [
      '-hide_banner',
      '-loglevel',
      'error',
      '-y',
      ...input,
      file,
    ]);
  return file;
}

const TYPES: Partial<Record<string, string>> = {
  png: 'image/png',
  mp4: 'video/mp4',
  mp3: 'audio/mpeg',
  gif: 'image/gif',
};

/** Uploads a file with the page's token and waits until the server has processed it. */
async function upload(
  page: Page,
  file: string,
  description: string,
): Promise<string> {
  const name = file.split('/').at(-1) ?? file;
  return page.evaluate(
    async ({ data, type, name, description }) => {
      const state = JSON.parse(
        document.getElementById('initial-state')?.textContent ?? '{}',
      );
      const headers = { Authorization: `Bearer ${state.meta?.access_token}` };
      const bytes = Uint8Array.from(atob(data), (ch) => ch.charCodeAt(0));
      const form = new FormData();
      form.append('file', new Blob([bytes], { type }), name);
      form.append('description', description);
      let response = await fetch('/api/v2/media', {
        method: 'POST',
        headers,
        body: form,
      });
      let attachment = await response.json();
      if (!response.ok)
        throw new Error(
          `upload of ${name}: ${response.status} ${JSON.stringify(attachment).slice(0, 200)}`,
        );
      for (let i = 0; i < 60 && !attachment.url; i += 1) {
        await new Promise((done) => setTimeout(done, 1000));
        response = await fetch(`/api/v1/media/${attachment.id}`, { headers });
        if (response.status === 200) attachment = await response.json();
      }
      if (!attachment.url) throw new Error(`${name} was never processed`);
      return attachment.id;
    },
    {
      data: readFileSync(file).toString('base64'),
      type: TYPES[name.split('.').at(-1) ?? ''] ?? '',
      name,
      description,
    },
  );
}

/** The account's posts carrying a gallery marker, newest first, keyed by fixture. */
async function scan(page: Page, accountId: string) {
  const found: Record<string, string> = {};
  let maxId = '';
  for (let i = 0; i < 8; i += 1) {
    const statuses = must(
      await api(
        page,
        'GET',
        `/api/v1/accounts/${accountId}/statuses?limit=40&exclude_reblogs=true${maxId ? `&max_id=${maxId}` : ''}`,
      ),
      'scan',
    );
    if (!statuses.length) break;
    for (const status of statuses) {
      const key = `${status.content} ${status.spoiler_text}`.match(
        /\[gallery:([a-z-]+)\]/,
      )?.[1];
      // A thread is shown by its middle post: the one that replies and is replied to.
      if (key === 'thread' && !/2\/3/.test(status.content)) continue;
      if (key && !found[key]) found[key] = status.id;
    }
    maxId = statuses.at(-1).id;
  }
  return found;
}

/** Finds each fixture, by the saved index or by its marker, and makes the ones that are missing. */
async function ensureFixtures(
  page: Page,
  other: Page,
  me: Account,
  them: Account,
): Promise<Record<string, Made>> {
  const index: Record<string, Saved> = existsSync(INDEX)
    ? JSON.parse(readFileSync(INDEX, 'utf8'))
    : {};
  const pages: Record<Who, Page> = { me: page, them: other };
  const accounts: Record<Who, Account> = { me, them };
  const valid = async (key: string, who: Who) => {
    const saved = index[key];
    if (!saved?.id) return false;
    const { id } = saved;
    if (saved.who !== who) {
      // The fixture moved to the other account: remove the old one.
      await api(pages[saved.who], 'DELETE', `/api/v1/statuses/${id}`);
      delete index[key];
      return false;
    }
    const { status, json } = await api(
      pages[who],
      'GET',
      `/api/v1/statuses/${id}`,
    );
    return (
      status === 200 &&
      `${json.content} ${json.spoiler_text}`.includes(marker(key))
    );
  };
  let missing: Fixture[] = [];
  for (const fixture of FIXTURES)
    if (!(await valid(fixture.key, fixture.who ?? 'me'))) missing.push(fixture);
  if (missing.length) {
    // The index was lost or is stale: look for the posts by their markers before making new ones.
    const found: Record<Who, Record<string, string>> = {
      me: await scan(page, me.id),
      them: await scan(other, them.id),
    };
    missing = missing.filter((fixture) => {
      const who = fixture.who ?? 'me';
      const id = found[who][fixture.key];
      if (!id) return true;
      index[fixture.key] = { id, who };
      return false;
    });
  }
  for (const fixture of missing) {
    const who = fixture.who ?? 'me';
    const context: MakeContext = {
      page: pages[who],
      them,
      id: (key) => index[key]?.id,
      post: async (body) =>
        must(
          await api(pages[who], 'POST', '/api/v1/statuses', body),
          `post ${fixture.key}`,
        ),
      upload: (file, description) => upload(pages[who], file, description),
    };
    const status = await fixture.make(context);
    index[fixture.key] = { id: status.id, who };
    writeFileSync(INDEX, JSON.stringify(index, null, 2));
    console.log(`  made the ${fixture.key} fixture`);
  }
  writeFileSync(INDEX, JSON.stringify(index, null, 2));
  return Object.fromEntries(
    Object.entries(index).map(([key, value]) => [
      key,
      { ...value, account: accounts[value.who] },
    ]),
  );
}

/**
 * The custom emoji the rich post uses, made through the admin form if the server lacks it. Its
 * presence is read from the admin list: /api/v1/custom_emojis is cached for three minutes, as
 * upstream's render_with_cache does, so a new emoji is not in it at once.
 */
async function ensureEmoji(page: Page) {
  const listed = async () => {
    await page.goto(url(`/admin/custom_emojis?local=1&shortcode=${EMOJI}`));
    await settle(page);
    return page
      .getByText(`:${EMOJI}:`, { exact: true })
      .first()
      .isVisible()
      .catch(() => false);
  };
  if (await listed()) return;
  await page.goto(url('/admin/custom_emojis/new'));
  await settle(page);
  await page.fill('#custom_emoji_shortcode', EMOJI);
  await page.setInputFiles(
    '#custom_emoji_image',
    png('gallery-emoji.png', 64, 64, [
      [250, 120, 30],
      [255, 230, 120],
    ]),
  );
  await Promise.all([
    page.waitForNavigation({ timeout: 20000 }).catch(() => {}),
    page.locator('form button[type=submit]').first().click(),
  ]);
  await settle(page);
  if (!(await listed())) throw new Error('the custom emoji was not made');
  console.log('  made the custom emoji');
}

/** Gives the other account a full profile: bio, four fields, avatar, header and the bot flag. */
async function ensureProfile(other: Page) {
  const avatar = readFileSync(
    png('gallery-avatar.png', 256, 256, [
      [60, 120, 220],
      [250, 250, 250],
    ]),
  ).toString('base64');
  const header = readFileSync(
    png('gallery-header.png', 1500, 500, [
      [30, 160, 140],
      [20, 60, 90],
      [240, 200, 120],
    ]),
  ).toString('base64');
  const result = await other.evaluate(
    async ({ avatar, header }) => {
      const state = JSON.parse(
        document.getElementById('initial-state')?.textContent ?? '{}',
      );
      const toBlob = (data: string) =>
        new Blob([Uint8Array.from(atob(data), (ch) => ch.charCodeAt(0))], {
          type: 'image/png',
        });
      const form = new FormData();
      form.append('display_name', 'Smoke Helper');
      form.append(
        'note',
        'Helps the smoke tests along. Likes #SmokeGallery and https://joinmastodon.org',
      );
      form.append('bot', 'true');
      const fields: [name: string, value: string][] = [
        ['Website', 'https://joinmastodon.org'],
        ['Pronouns', 'they/them'],
        ['Location', 'Localhost'],
        ['Emoji', '🐘 and friends'],
      ];
      fields.forEach(([name, value], i) => {
        form.append(`fields_attributes[${i}][name]`, name);
        form.append(`fields_attributes[${i}][value]`, value);
      });
      form.append('avatar', toBlob(avatar), 'avatar.png');
      form.append('header', toBlob(header), 'header.png');
      const response = await fetch('/api/v1/accounts/update_credentials', {
        method: 'PATCH',
        headers: { Authorization: `Bearer ${state.meta?.access_token}` },
        body: form,
      });
      return {
        status: response.status,
        json: await response.json().catch(() => null),
      };
    },
    { avatar, header },
  );
  return must(result, 'profile');
}

/** Waits for every image in `scope` to load, and names the ones that did not. */
async function imagesLoad(scope: Locator) {
  const broken = await scope.evaluate(async (node) => {
    const images = [...node.querySelectorAll('img')].filter((img) =>
      img.checkVisibility(),
    );
    const settled = (img: HTMLImageElement) =>
      new Promise<void>((done) => {
        if (img.complete) {
          done();
          return;
        }
        img.addEventListener('load', () => done(), { once: true });
        img.addEventListener('error', () => done(), { once: true });
      });
    await Promise.all(
      images.map((img) =>
        Promise.race([
          settled(img),
          new Promise((done) => setTimeout(done, 8000)),
        ]),
      ),
    );
    return images
      .filter((img) => !img.naturalWidth)
      .map((img) => img.currentSrc || img.src);
  });
  if (broken.length)
    throw new Error(`images did not load: ${broken.join(', ').slice(0, 300)}`);
}

/** Photographs `target` in the light and the dark theme; returns the two file names. */
async function photograph(page: Page, target: Locator, name: string) {
  const files: string[] = [];
  const before = await page.evaluate(() =>
    document.documentElement.getAttribute('data-color-scheme'),
  );
  for (const scheme of ['light', 'dark']) {
    await page.evaluate(
      (s: string) =>
        document.documentElement.setAttribute('data-color-scheme', s),
      scheme,
    );
    await page.waitForTimeout(150);
    await target.scrollIntoViewIfNeeded().catch(() => {});
    const box = await target.boundingBox();
    if (!box) throw new Error(`${name} has nothing to photograph`);
    const file = `${name}-${scheme}.png`;
    const scroll = await page.evaluate(() => ({
      x: window.scrollX,
      y: window.scrollY,
    }));
    await page.screenshot({
      path: join(DIR, file),
      fullPage: true,
      clip: {
        x: box.x + scroll.x,
        y: box.y + scroll.y,
        width: box.width,
        height: Math.min(box.height, 1400),
      },
    });
    files.push(file);
  }
  await page.evaluate(
    (s: string | null) =>
      s === null
        ? document.documentElement.removeAttribute('data-color-scheme')
        : document.documentElement.setAttribute('data-color-scheme', s),
    before,
  );
  return files;
}

/** What makes each variant that variant, checked on its own page. */
const CHECKS: Partial<Record<string, Check>> = {
  rich: async (page, shown, { them }) => {
    if (
      !(await shown
        .locator(`a[href*="/@${them.username}"]`)
        .first()
        .isVisible()
        .catch(() => false))
    )
      throw new Error('the mention is not a link to the account');
    if ((await shown.locator('a[href*="/tags/"]').count()) < 2)
      throw new Error('the hashtags are not links');
    if (
      !(await shown
        .locator('a[href^="https://joinmastodon.org"]')
        .first()
        .isVisible()
        .catch(() => false))
    )
      throw new Error('the link is not a link');
    if (
      !(await shown
        .locator(`img[alt=":${EMOJI}:"]`)
        .first()
        .isVisible()
        .catch(() => false))
    )
      throw new Error('the custom emoji is not shown');
  },
  rtl: async (page, shown) => {
    const fromRight = await shown.evaluate((node) => {
      const walker = document.createTreeWalker(node, NodeFilter.SHOW_TEXT, {
        acceptNode: (t: Node) =>
          /[؀-ۿ]/.test((t as Text).data)
            ? NodeFilter.FILTER_ACCEPT
            : NodeFilter.FILTER_SKIP,
      });
      const text = walker.nextNode();
      if (!text) return null;
      const range = document.createRange();
      range.setStart(text, 0);
      range.setEnd(text, 1);
      const first = range.getBoundingClientRect();
      const line = text.parentElement?.getBoundingClientRect();
      if (!line) return null;
      return line.right - first.right < line.width / 4;
    });
    if (fromRight === null) throw new Error('the Arabic text is not shown');
    if (!fromRight)
      throw new Error('the Arabic text does not start from the right');
  },
  // Since 5.0 the hidden text stays in place, blurred and inert, until the warning is opened.
  cw: async (page, shown) => {
    const hidden = shown.locator('[inert]', {
      hasText: 'Hidden behind a warning',
    });
    if ((await hidden.count()) !== 1)
      throw new Error('the text is not held back before the warning is opened');
    await shown.getByRole('button', { name: /^show/i }).first().click();
    await hidden.waitFor({ state: 'detached', timeout: 3000 });
    await shown
      .getByText('Hidden behind a warning')
      .first()
      .waitFor({ timeout: 3000 });
  },
  image: async (page, shown) => {
    if (
      (await shown.locator('img[alt="Orange and yellow bands"]').count()) !== 1
    )
      throw new Error('the image or its alt text is missing');
  },
  four: async (page, shown) => {
    const count = await shown.locator('img[alt^="Image "]').count();
    if (count !== 4) throw new Error(`${count} of the four images are shown`);
  },
  sensitive: async (page, shown) => {
    const reveal = shown
      .getByRole('button', { name: /show media|sensitive/i })
      .first();
    await reveal.waitFor({ timeout: 3000 });
    await reveal.click();
    await shown
      .getByRole('button', { name: /^hide/i })
      .first()
      .waitFor({ timeout: 3000 });
  },
  video: async (page, shown) => {
    if (!(await shown.locator('video').count()))
      throw new Error('there is no video player');
  },
  audio: async (page, shown) => {
    if (!(await shown.locator('audio').count()))
      throw new Error('there is no audio player');
  },
  gif: async (page, shown) => {
    if (!(await shown.locator('video').count()))
      throw new Error('the GIF is not played as a video');
  },
  poll: async (page, shown) => {
    const count = await shown.getByRole('radio').count();
    if (count !== 3)
      throw new Error(`the poll offers ${count} single answers, not 3`);
  },
  'poll-multiple': async (page, shown) => {
    const count = await shown.getByRole('checkbox').count();
    if (count !== 4)
      throw new Error(`the poll offers ${count} ticked answers, not 4`);
  },
  'poll-closed': async (page, shown, { status }) => {
    if (!status.poll?.expired) return;
    if (
      !(await shown
        .getByText(/closed/i)
        .first()
        .isVisible()
        .catch(() => false))
    )
      throw new Error('the closed poll does not say so');
    if (
      await shown
        .getByRole('button', { name: /^vote$/i })
        .isVisible()
        .catch(() => false)
    )
      throw new Error('the closed poll still takes votes');
  },
  quote: async (page, shown) => {
    if (
      !(await shown
        .getByText('A plain post.')
        .first()
        .isVisible()
        .catch(() => false))
    )
      throw new Error('the quoted post is not shown');
  },
  thread: async (page) => {
    for (const part of ['1/3', '2/3', '3/3']) {
      if (
        !(await main(page)
          .getByText(`A thread, ${part}`)
          .first()
          .isVisible()
          .catch(() => false))
      )
        throw new Error(`part ${part} of the thread is not shown`);
    }
  },
  // The header marks the post with an asterisk; the version history opens from the date in the
  // meta row below it, beside the "Edited" badge.
  edited: async (page) => {
    if (
      !(await main(page)
        .getByText('Edited', { exact: true })
        .first()
        .isVisible()
        .catch(() => false))
    )
      throw new Error('the post is not marked as edited');
    await main(page).locator('button[class*=editedButton]').first().click();
    const versions = page.getByRole('menu').last().getByRole('menuitem');
    await versions.first().waitFor({ timeout: 3000 });
    if ((await versions.count()) < 2)
      throw new Error('the version history lists fewer than two versions');
    await page.keyboard.press('Escape');
  },
};

/** The fixture saved under `key`: ensureFixtures makes every one, so a missing one is a bug. */
function made(fixtures: Record<string, Made>, key: string) {
  const fixture = fixtures[key];
  if (!fixture) throw new Error(`the ${key} fixture is missing`);
  return fixture;
}

export async function galleryPass(browser: Browser, page: Page, rec: Recorder) {
  console.log('— gallery');
  await rec.pace();
  mkdirSync(DIR, { recursive: true });
  const otherContext = await newContext(browser);
  await otherContext.addInitScript(CSP_PROBE);
  const other = await otherContext.newPage();
  rec.attach(other);
  await page.goto(url('/home'));
  await settle(page, 800);
  const me = await session(page);
  const shots: Shot[] = [];
  let fixtures: Record<string, Made>;
  let them: Account;

  try {
    rec.step = 'gallery: fixtures';
    const helper = await helperSession(page, other, rec);
    await other.goto(url('/home'));
    await settle(other, 800);
    them = await session(other);
    await ensureEmoji(page);
    await ensureProfile(other);
    fixtures = await ensureFixtures(page, other, me, them);
    // A boost and a pin, shown on the profile.
    await api(
      page,
      'POST',
      `/api/v1/statuses/${made(fixtures, 'theirs').id}/reblog`,
    );
    const plain = made(fixtures, 'plain').id;
    // A second pin is refused with 422 ("Duplicate record", the unique index), so pin it once.
    if (!(await api(page, 'GET', `/api/v1/statuses/${plain}`)).json.pinned)
      await api(page, 'POST', `/api/v1/statuses/${plain}/pin`);
    console.log(
      `  ${Object.keys(fixtures).length} fixtures, other account @${helper.username}`,
    );
  } catch (error) {
    rec.fail(
      'setup',
      `gallery fixtures could not be made: ${(error instanceof Error ? error.message : String(error)).split('\n', 1)[0]}`,
    );
    await otherContext.close();
    return { done: false };
  }

  await page.goto(url('/home'));
  await settle(page, 800);
  for (const fixture of FIXTURES) {
    const { id, account } = made(fixtures, fixture.key);
    const entry: Shot = {
      key: fixture.key,
      label: fixture.label,
      path: `/@${account.username}/${id}`,
      files: [],
      ok: false,
    };
    entry.ok = await act(page, rec, `gallery: ${fixture.label}`, async () => {
      await go(page, entry.path);
      const shown = main(page).locator(`article[data-id="${id}"]`).first();
      await shown.waitFor({ timeout: 10000 });
      await imagesLoad(shown);
      const { json: status } = await api(page, 'GET', `/api/v1/statuses/${id}`);
      await CHECKS[fixture.key]?.(page, shown, { them, status });
      await imagesLoad(shown);
      entry.files = await photograph(page, shown, fixture.key);
    });
    shots.push(entry);
  }

  const profile: Shot = {
    key: 'profile',
    label: 'Profile with fields, avatar, header and bot flag',
    path: `/@${them.username}`,
    files: [],
    ok: false,
  };
  profile.ok = await act(page, rec, 'gallery: a full profile', async () => {
    await go(page, profile.path);
    const column = main(page);
    await column.getByText('Smoke Helper').first().waitFor({ timeout: 10000 });
    for (const field of ['Website', 'Pronouns', 'Location', 'Emoji']) {
      if (
        !(await column
          .getByText(field, { exact: true })
          .first()
          .isVisible()
          .catch(() => false))
      )
        throw new Error(`the ${field} field is not shown`);
    }
    if (
      !(await column
        .getByText(/automated|bot/i)
        .first()
        .isVisible()
        .catch(() => false))
    )
      throw new Error('the bot flag is not shown');
    await imagesLoad(column);
    const header = await column.evaluate((node) =>
      [...node.querySelectorAll('img')].some((img) => img.naturalWidth >= 1000),
    );
    if (!header) throw new Error('the header image is not shown');
    profile.files = await photograph(page, column, 'profile');
  });
  shots.push(profile);

  const timeline: Shot = {
    key: 'profile-posts',
    label: 'Pinned post and boost on a profile',
    path: `/@${me.username}`,
    files: [],
    ok: false,
  };
  timeline.ok = await act(
    page,
    rec,
    'gallery: a pinned post and a boost on a profile',
    async () => {
      await go(page, timeline.path);
      const pinned = main(page)
        .locator('article[data-id]', { hasText: marker('plain') })
        .filter({ hasText: /pinned/i })
        .first();
      await pinned.waitFor({ timeout: 10000 });
      // Photographed before scrolling: off-screen posts render without their "Pinned" line.
      const pinnedFiles = await photograph(page, pinned, 'pinned');
      const boosted = main(page)
        .locator('article[data-id]', { hasText: marker('theirs') })
        .filter({ hasText: /boosted/i })
        .first();
      // Newer posts may come first: scroll until the profile has loaded the boost, then bring
      // it into view. Off-screen posts render without their "boosted" line, so a scroll that
      // jumps past it never sees it.
      const theirs = main(page)
        .locator('article[data-id]', { hasText: marker('theirs') })
        .first();
      for (let i = 0; i < 8 && (await theirs.count()) === 0; i += 1) {
        await page.mouse.wheel(0, 3000);
        await settle(page, 600);
      }
      await theirs.scrollIntoViewIfNeeded();
      await settle(page, 600);
      await boosted.waitFor({ timeout: 10000 });
      timeline.files = [
        ...pinnedFiles,
        ...(await photograph(page, boosted, 'boosted')),
      ];
    },
  );
  shots.push(timeline);

  await otherContext.close();
  writeGallery(shots);
  console.log(`  gallery: ${join(DIR, 'index.html')}`);
  return {
    done: true,
    fixtures: shots.length,
    failed: shots.filter((s) => !s.ok).map((s) => s.key),
  };
}

function writeGallery(shots: Shot[]) {
  const entities: Partial<Record<string, string>> = {
    '&': '&amp;',
    '<': '&lt;',
    '>': '&gt;',
    '"': '&quot;',
  };
  const escape = (text: string) =>
    text.replace(/[&<>"]/g, (ch) => entities[ch] ?? ch);
  const figures = shots
    .map(
      (shot) => `<section class="${shot.ok ? 'ok' : 'failed'}">
  <h2>${escape(shot.label)} <small>${shot.ok ? '' : 'failed'} <a href="${escape(url(shot.path))}">${escape(shot.path)}</a></small></h2>
  <div class="shots">${shot.files.map((file) => `<figure><img src="${escape(file)}" alt=""><figcaption>${escape(file)}</figcaption></figure>`).join('')}</div>
</section>`,
    )
    .join('\n');
  writeFileSync(
    join(DIR, 'index.html'),
    `<!doctype html>
<meta charset="utf-8">
<title>Smoke gallery</title>
<style>
  body { font: 14px system-ui, sans-serif; margin: 24px; background: #f4f4f6; color: #222; }
  section { margin-bottom: 32px; }
  section.failed h2 { color: #b00020; }
  h2 { font-size: 16px; margin: 0 0 8px; }
  small { font-weight: normal; color: #666; margin-left: 8px; }
  .shots { display: flex; gap: 16px; flex-wrap: wrap; align-items: flex-start; }
  figure { margin: 0; }
  figure img { max-width: 600px; border: 1px solid #ccc; display: block; }
  figcaption { color: #666; font-size: 12px; }
</style>
<h1>Smoke gallery</h1>
<p>${shots.filter((s) => s.ok).length} of ${shots.length} variants passed their checks. Each is shown in the light and the dark theme.</p>
${figures}
`,
  );
}
