import { readFileSync } from 'node:fs';

/** The English messages as they stand, so an edited English text is kept over its default. */
const currentTranslations: Partial<Record<string, string>> = JSON.parse(
  readFileSync(
    new URL('../app/mastodon/locales/en.json', import.meta.url),
    'utf8',
  ),
);

export const format = (
  msgs: Record<string, { defaultMessage?: string }>,
): Record<string, string | undefined> => {
  const results: Record<string, string | undefined> = {};
  for (const [id, msg] of Object.entries(msgs)) {
    results[id] = currentTranslations[id] || msg.defaultMessage;
  }
  return results;
};
