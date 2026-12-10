// What the browser pass sees but does not count as failures. Every entry says why it is right:
// upstream answers the same way. Nothing goes here to make a run pass.
import type { AllowRule } from './lib.ts';

const page = (path: string) =>
  new RegExp(`^GET ${path.replace(/[.?]/g, '\\$&')}$`);

// An audit finding of one rule on one kind of element, on any page and in any theme.
const a11y = (rule: string, element: string) =>
  new RegExp(
    `^(light|dark|signed out) \\S+: ${rule} \\((critical|serious), \\d+×\\) ${element}$`,
  );

export const ALLOW: AllowRule[] = [
  {
    step: /: tidy$/,
    kind: /^http 429$/,
    detail: /^DELETE \/api\/v1\/statuses\/\d+$/,
    why: 'Upstream allows 30 deletions per account in 30 minutes (throttle_api_delete). A tidy that finds them used up leaves its posts to a later run.',
  },
  // Accessibility debts in upstream's own web app and admin templates, carried here unchanged.
  // Each names its rule and element, so any other finding still fails the audit.
  {
    step: /^audit: /,
    kind: /^a11y$/,
    detail: a11y(
      'aria-required-children',
      String.raw`\.item-list — Element has children which are not allowed: button`,
    ),
    why: "Upstream's scrollable list (components/scrollable_list/index.jsx) renders its Load more button inside the role=feed ItemList, which may only hold articles.",
  },
  {
    step: /^audit: /,
    kind: /^a11y$/,
    detail: a11y(
      'label-content-name-mismatch',
      String.raw`(button\[aria-labelledby="_r_\*_"\]|#_r_\*_-trigger|\._comp_status__actionsButtonGap|\._comp_button__clipPadding) — Text inside the element is not included in the accessible name`,
    ),
    why: "Upstream's action bar (components/status/action_bar.tsx) names its buttons Reply, Boost or quote and Like while they show only the count.",
  },
  {
    step: /^audit: /,
    kind: /^a11y$/,
    detail: a11y(
      'nested-interactive',
      String.raw`(article\[aria-posinset="\d+"\] > div > div > )?\.notification-(group--[a-z-]+(\.notification-group(\[role="button"\]|\.focusable))?|ungrouped) — (Element has focusable descendants\. Move them outside of the element, or remove them\.|Using a negative tabindex on an element inside an interactive control does not prevent assistive technologies from focusing the element \(even with aria-hidden="true"\))`,
    ),
    why: 'Upstream makes each notification a role=button for keyboard navigation (notifications_v2/components/notification_group_with_status.tsx, notification_with_status.tsx), with its links and buttons inside. axe names it by [role="button"] or by .focusable, whichever is unique on the page.',
  },
  {
    step: /^audit: /,
    kind: /^a11y$/,
    detail: a11y(
      '(image-alt|link-name)',
      String.raw`\.media-gallery__item(\.media-gallery__item--[a-z-]+)* > \.media-gallery__item-thumbnail\[target="_blank"\]\[rel="noopener"\]( > img\[[^\]]+\])? — (Element does not have an alt attribute|Element is in tab order and does not have accessible text)`,
    ),
    why: "Upstream's media gallery gives an image its description as alt (components/media_gallery.jsx, alt={description}); a picture posted without one has no alt, and its link no text.",
  },
  {
    step: /^audit: /,
    kind: /^a11y$/,
    detail: a11y(
      'link-in-text-block',
      String.raw`\.mention — The link has insufficient color contrast of [\d.]+:1 with the surrounding text\. .*`,
    ),
    why: "Upstream's stylesheet sets mentions apart by colour alone, with text-decoration: none (styles/mastodon/components.scss).",
  },
  {
    step: /^audit: /,
    kind: /^a11y$/,
    detail: a11y(
      'link-name',
      String.raw`\._comp_account_header__avatarWrapper > a\[rel="noopener"\]\[target="_blank"\] — Element is in tab order and does not have accessible text`,
    ),
    why: "Upstream's profile header links the avatar with the avatar's description as its only text (components/account_header/index.tsx); accounts have none unless they write one.",
  },
  {
    step: /^audit: \/admin\/accounts$/,
    kind: /^a11y$/,
    detail: a11y(
      'select-name',
      String.raw`#(origin|status|role_ids|order) — Element does not have an implicit \(wrapped\) <label>`,
    ),
    why: "Upstream's account filters are selects headed by a <strong>, not labelled (admin/accounts/index.html.haml).",
  },
  {
    step: /^audit: \/admin\/accounts$/,
    kind: /^a11y$/,
    detail: a11y(
      'label',
      String.raw`#(batch_checkbox_all|form_account_batch_account_ids_N) — Element does not have an implicit \(wrapped\) <label>`,
    ),
    why: 'Upstream wraps the batch checkboxes in labels with no text (admin/accounts/index.html.haml, _account.html.haml).',
  },
  {
    step: /^audit: \/admin\/accounts$/,
    kind: /^a11y$/,
    detail: a11y(
      'image-alt',
      String.raw`.*\.account__avatar-wrapper > \.account__avatar\[.* — .*`,
    ),
    why: "Upstream's account_link_to (helpers/home_helper.rb) draws the avatar with image_tag and no alt.",
  },
  {
    step: /^helper: sign up with the invite$/,
    kind: /^http 404$/,
    detail: /^GET \/api\/v1\/accounts\/lookup\?acct=/,
    why: 'The sign-up form checks whether the username is taken by looking it up (entrypoints/public.tsx); a 404 is the answer that it is free.',
  },
  {
    step: /^GET \/admin\/(username_blocks|announcements)\/\d+\/edit$/,
    kind: /^http 404$/,
    detail: /^GET \/admin\/(username_blocks|announcements)\/\d+\/edit$/,
    why: "The audit log links each entry's target to its edit page even after it was deleted (Admin::ActionLogsHelper#log_target); upstream answers those links with 404.",
  },
  {
    step: /^(signed out: )?GET \/@[^/]+\/\d+\/quotes$/,
    kind: /^http 401$/,
    detail: /^GET \/api\/v1\/statuses\/\d+\/quotes$/,
    why: "Upstream's quotes list is `doorkeeper_authorize! :read`: signed out, the web app's request is refused with 401.",
  },
  {
    step: page('/oauth/authorize'),
    kind: /^http 400$/,
    detail: /^GET \/oauth\/authorize$/,
    why: 'Doorkeeper answers an authorization request without client_id with its 400 error page.',
  },
  {
    step: /^GET \/oauth\/applications/,
    kind: /^http 403$/,
    detail: /^GET \/oauth\/applications/,
    why: "Upstream's Doorkeeper admin_authenticator is `head 403`: apps are managed under /settings/applications.",
  },
  ...[
    '/intent',
    '/unsubscribe',
    '/email_subscriptions/confirmation',
    '/authorize_interaction',
  ].map((path) => ({
    step: page(path),
    kind: /^http 404$/,
    detail: new RegExp(`^GET ${path}$`),
    why: `${path} without its uri/token parameter has nothing to show; upstream answers 404.`,
  })),
  {
    step: /^GET \/admin\/moderation_(subscriptions|suggestions)/,
    kind: /^http 404$/,
    detail: /^GET \/admin\/moderation_(subscriptions|suggestions)/,
    why: 'Behind the moderation_subscriptions feature flag, off by default: upstream raises a routing error (404).',
  },
  {
    step: page('/admin/software_updates'),
    kind: /^http 404$/,
    detail: /^GET \/admin\/software_updates$/,
    why: 'Documented deviation: the update check is off by default, and upstream 404s this page when it is.',
  },
  {
    kind: /^http 404$/,
    detail: /^GET \/api\/v1\/instance\/terms_of_service$/,
    why: 'No terms of service are published: upstream raises RecordNotFound (404) and the page shows its empty state.',
  },
];
