// The form pass. Every settings page is saved unchanged. Then, for each kind of record the
// settings and admin pages manage, one is created through its real form with made-up values,
// found in its list, opened and saved unchanged, and deleted through the page's own control.
import { writeFileSync } from 'node:fs';
import { join } from 'node:path';

import type { Page } from 'playwright';

import type { ApiJson } from './app.ts';
import { BASE, OUT, pathOf, RUN, settle, signIn, url } from './lib.ts';
import type { AppRoute, Credentials, Recorder } from './lib.ts';

/** The signed-in account, as far as the forms need it. */
interface Me {
  username: string;
}

/** A settings page saved as it stands, with fields to fill only where upstream left them blank. */
type SavedPage =
  | string
  | { path: string; blank: Record<string, (me: Me) => string> };

/** A kind of record the settings and admin pages manage, and how to make and remove one. */
export interface RecordKind {
  name: string;
  /** The page with the form that makes one. */
  form: string;
  /** The page that lists them. */
  list: string;
  /** The text the record shows in its list: the run's marker by default, null when it shows none. */
  text?: string | null;
  /** Values for fields the generic filler cannot guess, by CSS selector. */
  fill?: Record<string, string>;
  select?: Record<string, string>;
  /** Boxes to tick. */
  check?: string[];
  /** A file in OUT to upload. */
  file?: string;
  /** The form wants another account's handle. */
  alias?: boolean;
  /** True where the record cannot be made on this server (nor upstream). */
  unless?: () => boolean;
  /** The refusal that is the right outcome here. */
  refusal?: RegExp;
  noEdit?: boolean;
  noDelete?: boolean;
  /** Edited through the link on its name instead of an edit link. */
  editVia?: 'name';
  /** Deleted from its edit page instead of from the list. */
  deleteVia?: 'edit';
  /** A selector present while the record exists, for a record named on its own page. */
  gone?: string;
  /** Its controls are anywhere on the page, not next to its text. */
  wholePage?: boolean;
}

/** Pages whose form is saved as it stands: saving unchanged settings must always work. */
export const SAVE_UNCHANGED: SavedPage[] = [
  '/settings/privacy',
  '/settings/verification',
  '/settings/preferences/appearance',
  '/settings/preferences/posting_defaults',
  '/settings/preferences/notifications',
  '/settings/preferences/other',
  '/statuses_cleanup',
  // Upstream requires a contact on this page; fill it only where it is blank.
  {
    path: '/admin/settings/branding',
    blank: {
      '#form_admin_settings_site_contact_username': (me) => me.username,
      '#form_admin_settings_site_contact_email': (me) =>
        `${me.username}@example.com`,
    },
  },
  '/admin/settings/about',
  '/admin/settings/registrations',
  '/admin/settings/discovery',
  '/admin/settings/content_retention',
  '/admin/settings/appearance',
  '/admin/settings/crawlers',
  '/admin/settings/external',
];

const host = new URL(BASE).host;
const n = Number.parseInt(RUN.slice(-4), 36) % 250;

/**
 * Each kind of record: where its form is, where it is listed, and any field the generic filler
 * cannot guess. `fill` maps a CSS selector to a value; `check` lists boxes to tick.
 */
export const RECORDS: RecordKind[] = [
  {
    name: 'filter',
    form: '/filters/new',
    list: '/filters',
    check: ['input[type=checkbox][name="custom_filter[context][]"]'],
  },
  // Upstream's domain check refuses a handle whose domain has a port, so on a server like
  // localhost:3000 no alias can be made, upstream or here.
  {
    name: 'account alias',
    form: '/settings/aliases',
    list: '/settings/aliases',
    alias: true,
    unless: () => instanceDomain.includes(':'),
  },
  {
    name: 'application',
    form: '/settings/applications/new',
    list: '/settings/applications',
    editVia: 'name',
  },
  {
    name: 'import',
    form: '/settings/imports',
    list: '/settings/imports',
    select: { 'select[name="form_import[type]"]': 'domain_blocking' },
    file: 'domains.csv',
    noEdit: true,
    noDelete: true,
    text: null,
  },
  { name: 'rule', form: '/admin/rules/new', list: '/admin/rules' },
  {
    name: 'announcement',
    form: '/admin/announcements/new',
    list: '/admin/announcements',
  },
  {
    name: 'warning preset',
    form: '/admin/warning_presets',
    list: '/admin/warning_presets',
  },
  {
    name: 'role',
    form: '/admin/roles/new',
    list: '/admin/roles',
    deleteVia: 'edit',
  },
  {
    name: 'custom emoji',
    form: '/admin/custom_emojis/new',
    list: `/admin/custom_emojis?local=1&shortcode=${RUN}`,
    file: 'emoji.png',
    noEdit: true,
  },
  // The instances list is a materialized view refreshed on a schedule; the instance's own page
  // shows the block at once, with its Edit and Undo controls.
  {
    name: 'domain block',
    form: '/admin/domain_blocks/new',
    list: `/admin/instances/${RUN}.example`,
    text: `${RUN}.example`,
    wholePage: true,
    gone: 'a[href*="/admin/domain_blocks/"][href$="/edit"]',
  },
  {
    name: 'email domain block',
    form: '/admin/email_domain_blocks/new',
    list: '/admin/email_domain_blocks',
    text: `${RUN}.example`,
    noEdit: true,
  },
  {
    name: 'IP block',
    form: '/admin/ip_blocks/new',
    list: '/admin/ip_blocks',
    fill: { 'input[name="ip_block[ip]"]': `192.0.2.${n}` },
    text: `192.0.2.${n}`,
    noEdit: true,
  },
  {
    name: 'username block',
    form: '/admin/username_blocks/new',
    list: '/admin/username_blocks',
  },
  // A relay is added by its handle, which must resolve: a made-up one is refused, upstream too.
  {
    name: 'relay',
    form: '/admin/relays/new',
    list: '/admin/relays',
    refusal: /could not resolve relay actor/i,
    noEdit: true,
  },
  {
    name: 'webhook',
    form: '/admin/webhooks/new',
    list: '/admin/webhooks',
    check: ['input[type=checkbox][name="webhook[events][]"]'],
    text: `https://${RUN}.example/hook`,
  },
  {
    name: 'invite',
    form: '/invites',
    list: '/invites',
    text: null,
    noEdit: true,
    noDelete: true,
  },
  {
    name: 'admin invite',
    form: '/admin/invites',
    list: '/admin/invites',
    text: null,
    noEdit: true,
    noDelete: true,
  },
];

const PNG = Buffer.from(
  'iVBORw0KGgoAAAANSUhEUgAAABAAAAAQCAYAAAAf8/9hAAAAGklEQVR4nGP8z8Dwn4ECwESJ5lEDRg0YAgYAAEkAAf8HbDYAAAAASUVORK5CYII=',
  'base64',
);

function fixtures() {
  writeFileSync(join(OUT, 'emoji.png'), PNG);
  writeFileSync(join(OUT, 'domains.csv'), `#domain\n${RUN}-import.example\n`);
}

const SAVE = /^(save|save changes|update|submit)$/i;
const NEVER =
  /delete|remove|sign out|log out|cancel|reset|publish|suspend|revoke|disable|regenerate|purge/i;
const ERRORS = '.field_with_errors, .error_notification, .flash-message.alert';

let creds: Credentials | undefined;
let instanceDomain = host;

/** Opens `path`, signing in again if the session was lost (which is itself a failure). */
async function open(page: Page, rec: Recorder, path: string) {
  await page.goto(url(path));
  await settle(page);
  if (pathOf(page.url()).startsWith('/auth/sign_in')) {
    rec.fail('signed out', `${path} sent the browser to the sign-in page`);
    if (!creds) throw new Error('signed out before the form pass began');
    await signIn(page, rec, creds);
    await page.goto(url(path));
    await settle(page);
  }
}

export async function formsPass(
  page: Page,
  rec: Recorder,
  _routes: AppRoute[],
  signInWith: Credentials,
) {
  console.log('— forms');
  creds = signInWith;
  fixtures();
  const results: { path?: string; record?: string; outcome: string }[] = [];

  // The signed-in account, from the web app's initial state (the API wants a token for this).
  await open(page, rec, '/home');
  const username = await page.evaluate(() => {
    const state: ApiJson = JSON.parse(
      document.getElementById('initial-state')?.textContent ?? '{}',
    );
    return state.accounts?.[state.meta?.me]?.username as string | undefined;
  });
  if (!username)
    throw new Error('could not read the signed-in account from the web app');
  const me: Me = { username };
  instanceDomain =
    (
      await (
        await page.context().request.get(url('/api/v2/instance'))
      )
        .json()
        .catch(() => ({}))
    ).domain ?? host;
  for (const entry of SAVE_UNCHANGED) {
    const { path, blank = {} } =
      typeof entry === 'string' ? { path: entry } : entry;
    rec.step = `save unchanged ${path}`;
    await open(page, rec, path);
    for (const [selector, value] of Object.entries(blank)) {
      const input = page.locator(selector);
      if ((await input.count()) && !(await input.inputValue()))
        await input.fill(value(me));
    }
    const outcome = await submit(page, rec, path, SAVE);
    results.push({ path, outcome });
    console.log(`  ${outcome} ${path}`);
  }

  for (const record of RECORDS) {
    results.push({
      record: record.name,
      outcome: await lifecycle(page, rec, record),
    });
  }
  return results;
}

/** Clicks the form's first submit button matching `label`, waits, and checks the outcome. */
async function submit(
  page: Page,
  rec: Recorder,
  path: string,
  label: RegExp,
  form = 'main form, .content form, form',
) {
  const button = await page.evaluateHandle(
    ({ form, label, never }) => {
      const labelRe = new RegExp(label.source, label.flags);
      const neverRe = new RegExp(never.source, never.flags);
      const text = (b: HTMLButtonElement | HTMLInputElement) =>
        (b.innerText || b.value || '').trim();
      const forms = new Set(document.querySelectorAll<HTMLFormElement>(form));
      // A button can sit outside its form and name it with `form="…"`: `b.form` follows that.
      for (const b of document.querySelectorAll<
        HTMLButtonElement | HTMLInputElement
      >('button, input[type=submit]')) {
        if (b.type !== 'submit' || b.disabled || !b.form || !forms.has(b.form))
          continue;
        if (/sign_out|\/search/.test(b.form.action)) continue;
        if (labelRe.test(text(b)) && !neverRe.test(text(b))) return b;
      }
      return null;
    },
    {
      form,
      label: { source: label.source, flags: label.flags },
      never: { source: NEVER.source, flags: NEVER.flags },
    },
  );
  if (!(await button.evaluate((b) => !!b))) {
    rec.fail('no form', `${path} has no submit button labelled ${label}`);
    return 'no form';
  }
  const before = page.url();
  const navigation = page
    .waitForNavigation({ timeout: 20000 })
    .catch(() => null);
  await button.evaluate((b) => b?.click());
  const response = await navigation;
  await settle(page);
  const errors = await page
    .$$eval(ERRORS, (nodes: HTMLElement[]) =>
      nodes.map((node) => node.innerText.trim()).filter(Boolean),
    )
    .catch(() => []);
  if (errors.length && rec.expectRefusal?.test(errors.join(' '))) {
    console.log(
      `  ok refused as expected: ${errors.at(-1)?.split('\n').at(-1)}`,
    );
    return 'refused as expected';
  }
  if (errors.length) {
    rec.fail('form refused', `${path}: ${errors.join(' | ').slice(0, 500)}`);
    return 'refused';
  }
  if (!response && page.url() === before) {
    rec.fail('no response', `${path}: submitting did nothing`);
    return 'nothing';
  }
  return 'ok';
}

/** Fills every empty field a person would have to fill, with a value that should pass. */
async function fill(page: Page, record: RecordKind) {
  const form = await page.evaluateHandle(() => {
    const forms = [...document.querySelectorAll('form')].filter(
      (f) =>
        !/sign_out|search/.test(f.action) &&
        f.querySelector('input:not([type=hidden]), textarea, select'),
    );
    return (
      forms.sort((a, b) => b.elements.length - a.elements.length)[0] ?? null
    );
  });
  if (!(await form.evaluate((f) => !!f))) return null;

  await form.evaluate(
    (f, { run, n }) => {
      if (!f) return;
      const set = (
        el: HTMLInputElement | HTMLTextAreaElement,
        value: string,
      ) => {
        const proto =
          el instanceof HTMLTextAreaElement
            ? HTMLTextAreaElement.prototype
            : HTMLInputElement.prototype;
        Object.getOwnPropertyDescriptor(proto, 'value')?.set?.call(el, value);
        el.dispatchEvent(new Event('input', { bubbles: true }));
        el.dispatchEvent(new Event('change', { bubbles: true }));
      };
      for (const el of f.querySelectorAll<
        HTMLInputElement | HTMLTextAreaElement | HTMLSelectElement
      >('input, textarea, select')) {
        if (
          el.disabled ||
          el.type === 'hidden' ||
          el.type === 'file' ||
          el.closest('[hidden]')
        )
          continue;
        const name = `${el.name} ${el.id}`.toLowerCase();
        if (el instanceof HTMLSelectElement) {
          if (!el.value && [...el.options].some((o) => o.value)) {
            el.value = [...el.options].find((o) => o.value)?.value ?? '';
            el.dispatchEvent(new Event('change', { bubbles: true }));
          }
          continue;
        }
        if (el.type === 'checkbox' || el.type === 'radio') {
          if (
            el instanceof HTMLInputElement &&
            el.type === 'radio' &&
            el.name &&
            !f.querySelector(`input[name="${CSS.escape(el.name)}"]:checked`)
          )
            el.checked = true;
          continue;
        }
        if (el.value) continue;
        let value: string;
        if (el.type === 'number') value = '1';
        else if (el.type === 'color' || /color/.test(name)) value = '#336699';
        else if (el.type === 'date') value = '2099-01-01';
        else if (el.type === 'datetime-local') value = '2099-01-01T12:00';
        else if (el.type === 'email' || /email(?!_domain)/.test(name))
          value = `${run}@example.com`;
        else if (
          el.type === 'url' ||
          /url|uri|inbox|endpoint|website/.test(name)
        )
          value = /inbox/.test(name)
            ? `https://${run}.example/inbox`
            : `https://${run}.example/hook`;
        else if (/acct|handle/.test(name)) value = `relay@${run}.example`;
        else if (/domain/.test(name)) value = `${run}.example`;
        else if (/\bip\b|\[ip\]/.test(name)) value = `192.0.2.${n}`;
        else if (/username|shortcode|\[name\]|tag/.test(name)) value = run;
        else if (
          el.required ||
          el.tagName === 'TEXTAREA' ||
          /title|text|keyword|phrase|comment|hint|label|name|jurisdiction|address|age/.test(
            name,
          )
        )
          value = `${run} text`;
        else continue;
        set(el, value);
      }
    },
    { run: RUN, n },
  );

  for (const [selector, value] of Object.entries(record.fill ?? {}))
    await page.fill(selector, value).catch(() => {});
  for (const [selector, value] of Object.entries(record.select ?? {}))
    await page.selectOption(selector, value).catch(() => {});
  for (const selector of record.check ?? []) {
    await page
      .$eval(selector, (box: HTMLInputElement) => {
        box.checked = true;
        box.dispatchEvent(new Event('change', { bubbles: true }));
      })
      .catch(() => {});
  }
  if (record.alias) {
    // Another account on this server, by its full handle.
    const instance: ApiJson = await (
      await page.context().request.get(url('/api/v2/instance'))
    )
      .json()
      .catch(() => ({}));
    await page
      .fill(
        'input[name="account_alias[acct]"]',
        `${process.env.SMOKE_OTHER_ACCOUNT || 'admin'}@${instance.domain ?? host}`,
      )
      .catch(() => {});
  }
  if (record.file) {
    const input = page.locator('input[type=file]').first();
    if (await input.count()) await input.setInputFiles(join(OUT, record.file));
  }
  return form;
}

async function lifecycle(
  page: Page,
  rec: Recorder,
  record: RecordKind,
): Promise<string> {
  const marker = record.text === undefined ? RUN : record.text;
  if (record.unless?.()) {
    console.log(
      `  skip ${record.name} (cannot be made on this server, upstream either)`,
    );
    return 'skipped';
  }
  rec.step = `create ${record.name} at ${record.form}`;
  await open(page, rec, record.form);
  if (
    pathOf(page.url()) !== record.form.split('?', 1)[0] &&
    !page.url().includes(record.form)
  ) {
    rec.fail('redirected', `${record.form} went to ${pathOf(page.url())}`);
    return 'unreachable';
  }
  const form = await fill(page, record);
  if (!form) {
    rec.fail('no form', `${record.form} has no form`);
    return 'no form';
  }
  // Some forms confirm first (an email domain's MX records, a domain block's impact): go on
  // through up to two more steps that offer the same form again.
  rec.expectRefusal = record.refusal;
  let outcome = await submit(page, rec, record.form, /.+/, 'form');
  rec.expectRefusal = null;
  if (outcome === 'refused as expected') return outcome;
  for (let i = 0; i < 2 && outcome === 'ok'; i += 1) {
    // A form that came back with a next step and no errors: a button named save or confirm.
    const next = await page.$(
      'form .actions button[type=submit][name=save], form .actions button[type=submit][name=confirm]',
    );
    if (
      !next ||
      !pathOf(page.url()).startsWith(
        (record.form.split('?', 1)[0] ?? record.form).replace(/\/new$/, ''),
      )
    )
      break;
    outcome = await submit(
      page,
      rec,
      record.form,
      new RegExp(`^${(await next.innerText()).trim()}$`),
      'form',
    );
  }
  console.log(`  ${outcome} create ${record.name}`);
  if (outcome !== 'ok' || marker === null) return outcome;

  rec.step = `find ${record.name} in ${record.list}`;
  await open(page, rec, record.list);
  if (
    !(await page.evaluate(
      (m: string) => document.body.innerText.includes(m),
      marker,
    ))
  ) {
    rec.fail(
      'not listed',
      `${record.name} "${marker}" is not on ${record.list} after creating it`,
    );
    return 'not listed';
  }

  if (!record.noEdit) {
    rec.step = `edit ${record.name}`;
    const edit = await control(
      page,
      record.wholePage ? null : marker,
      record.editVia === 'name' ? 'name' : 'edit',
    );
    if (edit) {
      await Promise.all([
        page.waitForNavigation({ timeout: 20000 }).catch(() => {}),
        edit.evaluate((el) => el?.click()),
      ]);
      await settle(page);
      const saved = await submit(
        page,
        rec,
        pathOf(page.url()),
        /save|update|submit/i,
      );
      console.log(`  ${saved} edit ${record.name}`);
    } else {
      rec.fail(
        'harness',
        `no edit link next to ${record.name} "${marker}" on ${record.list}`,
      );
    }
  }

  if (!record.noDelete) {
    rec.step = `delete ${record.name}`;
    await open(page, rec, record.list);
    let remove = await control(
      page,
      record.wholePage ? null : marker,
      'delete',
    );
    if (!remove && record.deleteVia === 'edit') {
      const edit = await control(page, marker, 'edit');
      if (edit) {
        await Promise.all([
          page.waitForNavigation({ timeout: 20000 }).catch(() => {}),
          edit.evaluate((el) => el?.click()),
        ]);
        await settle(page);
        remove = await control(page, null, 'delete');
      }
    }
    if (remove) {
      await Promise.all([
        page.waitForNavigation({ timeout: 20000 }).catch(() => {}),
        remove.evaluate((el) => el?.click()),
      ]);
      await settle(page);
      await open(page, rec, record.list);
      // A record shown on its own page (the instance of a domain block) stays named there; it is
      // gone when its controls are.
      const stillThere = record.gone
        ? (await page.locator(record.gone).count()) > 0
        : await page.evaluate(
            (m: string) => document.body.innerText.includes(m),
            marker,
          );
      if (stillThere) {
        rec.fail(
          'not deleted',
          `${record.name} "${marker}" is still on ${record.list} after deleting it`,
        );
        return 'not deleted';
      }
      console.log(`  ok delete ${record.name}`);
    } else if (await batchDelete(page, rec, marker)) {
      console.log(`  ok delete ${record.name}`);
    } else {
      rec.fail(
        'harness',
        `no delete control next to ${record.name} "${marker}" on ${record.list}`,
      );
    }
  }
  return 'ok';
}

/**
 * The edit link, name link or delete control in the smallest block around the text `marker`
 * (with no marker: anywhere in the page's content). Never the sign-out link, which is a DELETE
 * link too.
 */
async function control(
  page: Page,
  marker: string | null,
  kind: 'edit' | 'name' | 'delete',
) {
  const handle = await page.evaluateHandle(
    ({ marker, kind }) => {
      const signOut = (el: HTMLElement) =>
        /sign_out/.test(
          el.getAttribute('href') ?? el.closest('form')?.action ?? '',
        );
      const matches = (el: HTMLElement) => {
        if (
          signOut(el) ||
          el.closest('nav, .sidebar-wrapper, .admin-wrapper .sidebar')
        )
          return false;
        const text = (
          el.innerText ||
          (el as HTMLInputElement).value ||
          ''
        ).trim();
        if (kind === 'edit') {
          return (
            el.tagName === 'A' &&
            (/\/edit(\?|$)/.test(el.getAttribute('href') ?? '') ||
              /^edit$/i.test(text))
          );
        }
        if (kind === 'name')
          return (
            el.tagName === 'A' &&
            text.includes(marker ?? '') &&
            !el.dataset.method
          );
        const method = (
          el.dataset.method ??
          el
            .closest('form')
            ?.querySelector<HTMLInputElement>('input[name=_method]')?.value ??
          ''
        ).toLowerCase();
        if (el.tagName === 'A') return method === 'delete';
        return (
          /^(delete|remove|undo|unblock)/i.test(text) && method === 'delete'
        );
      };
      const content =
        document.querySelector('.content-wrapper .content, .content, main') ??
        document.body;
      if (marker === null)
        return (
          [
            ...content.querySelectorAll<HTMLElement>(
              'a, button, input[type=submit]',
            ),
          ].find(matches) ?? null
        );
      const walker = document.createTreeWalker(content, NodeFilter.SHOW_TEXT);
      const starts: (HTMLElement | null)[] = [];
      while (walker.nextNode()) {
        if ((walker.currentNode.textContent ?? '').includes(marker))
          starts.push(walker.currentNode.parentElement);
      }
      for (const start of starts) {
        for (
          let el: HTMLElement | null = start, depth = 0;
          el && el !== content && depth < 6;
          el = el.parentElement, depth += 1
        ) {
          const found = [
            ...el.querySelectorAll<HTMLElement>(
              'a, button, input[type=submit]',
            ),
          ].find(matches);
          if (found) return found;
          if (
            el.matches(
              'tr, li, .batch-table__row, .announcements-list__item, .applications-list__item, .filters-list__item',
            )
          )
            break;
        }
      }
      return null;
    },
    { marker, kind },
  );
  return (await handle.evaluate((el) => !!el)) ? handle : null;
}

/** A batch table: tick the row's box and press the toolbar's delete button. */
async function batchDelete(page: Page, rec: Recorder, marker: string) {
  const ticked = await page.evaluate((marker: string) => {
    for (const row of document.querySelectorAll<HTMLElement>(
      '.batch-table__row, tr',
    )) {
      if (!row.innerText.includes(marker)) continue;
      const box = row.querySelector<HTMLInputElement>('input[type=checkbox]');
      if (box) {
        box.checked = true;
        box.dispatchEvent(new Event('change', { bubbles: true }));
        return true;
      }
    }
    return false;
  }, marker);
  if (!ticked) return false;
  const button = await page.$(
    '.batch-table__toolbar button[name="delete"], .batch-table__toolbar button:has-text("Delete"), .batch-table__toolbar button:has-text("Unblock")',
  );
  if (!button) return false;
  await Promise.all([
    page.waitForNavigation({ timeout: 20000 }).catch(() => {}),
    button.evaluate((el) => {
      if (el instanceof HTMLElement) el.click();
    }),
  ]);
  await settle(page);
  if (
    await page.evaluate(
      (m: string) => document.body.innerText.includes(m),
      marker,
    )
  ) {
    rec.fail(
      'not deleted',
      `"${marker}" is still listed after deleting it from the batch table`,
    );
  }
  return true;
}
