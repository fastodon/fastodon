// Types for emoji-mart 3, which the picker uses through the emoji-mart-lazyload fork. That fork
// ships none, and @types/emoji-mart now only covers emoji-mart 5. These are the parts of the
// emoji-mart 3 types from DefinitelyTyped (MIT License, Copyright (c) Microsoft Corporation)
// the web app uses, with the sheet sizes it passes the picker.

declare module 'emoji-mart' {
  import type { CSSProperties, Component, JSX, MouseEvent } from 'react';

  export type EmojiSkin = 1 | 2 | 3 | 4 | 5 | 6;

  export interface BaseEmoji {
    id: string;
    name: string;
    colons: string;
    /** Reverse mapping to keyof emoticons */
    emoticons: string[];
    unified: string;
    skin: EmojiSkin | null;
    native: string;
  }

  export interface CustomEmoji {
    // id is overridden by short_names[0]
    id?: string | undefined;
    // colons is overridden by :id:
    colons?: string | undefined;
    name: string;
    /** Must contain at least one name. The first name is used as the unique id. */
    short_names: string[];
    emoticons?: string[] | undefined;
    keywords?: string[] | undefined;
    imageUrl: string;
  }

  export type EmojiData = BaseEmoji | CustomEmoji;

  export interface Data {
    compressed: boolean;
    categories: { id: string; name: string; emojis: string[] }[];
    emojis: Record<string, DataEmoji>;
    aliases: Record<string, string>;
  }

  /** An emoji in the picker's data, by its long or its compressed (one-letter) keys. */
  export interface DataEmoji {
    name?: string | undefined;
    a?: string | undefined;
    unified?: string | undefined;
    b?: string | undefined;
    non_qualified?: string | undefined;
    c?: string | undefined;
    has_img_apple?: boolean | undefined;
    d?: boolean | undefined;
    has_img_google?: boolean | undefined;
    e?: boolean | undefined;
    has_img_twitter?: boolean | undefined;
    f?: boolean | undefined;
    has_img_emojione?: boolean | undefined;
    g?: boolean | undefined;
    has_img_facebook?: boolean | undefined;
    h?: boolean | undefined;
    has_img_messenger?: boolean | undefined;
    i?: boolean | undefined;
    keywords?: string[] | undefined;
    j?: string[] | undefined;
    sheet?: number[] | undefined;
    k?: number[] | undefined;
    emoticons?: string[] | undefined;
    l?: string[] | undefined;
    text?: string | undefined;
    m?: string | undefined;
    short_names?: string[] | undefined;
    n?: string[] | undefined;
    added_in?: number | undefined;
    o?: number | undefined;
    sheet_x?: number | undefined;
    sheet_y?: number | undefined;
    skin_variations?: Record<string, SkinVariation> | undefined;
    obsoleted_by?: string | undefined;
    obsoletes?: string | undefined;
  }

  export interface SkinVariation {
    unified: string;
    non_qualified: null | string;
    image: string;
    sheet_x: number;
    sheet_y: number;
    added_in: string;
    has_img_apple: boolean;
    has_img_google: boolean;
    has_img_twitter: boolean;
    has_img_facebook: boolean;
    has_img_emojione?: boolean;
    has_img_messenger?: boolean;
    obsoleted_by?: string | undefined;
    obsoletes?: string | undefined;
  }

  export type BackgroundImageFn = (
    set: EmojiSet,
    sheetSize: EmojiSheetSize,
  ) => string;
  export type EmojiSet =
    | 'apple'
    | 'google'
    | 'twitter'
    | 'emojione'
    | 'messenger'
    | 'facebook';
  export type EmojiSheetSize = 16 | 20 | 32 | 64;

  export interface EmojiProps {
    onOver?(emoji: EmojiData, e: MouseEvent<HTMLElement>): void;
    onLeave?(emoji: EmojiData, e: MouseEvent<HTMLElement>): void;
    onClick?(emoji: EmojiData, e: MouseEvent<HTMLElement>): void;
    fallback?(emoji: EmojiData, props: EmojiProps): Component | JSX.Element;
    /** defaults to returning a png from unpkg.com-hosted emoji-datasource-${set} */
    backgroundImageFn?: BackgroundImageFn | undefined;
    native?: boolean | undefined;
    forceSize?: boolean | undefined;
    tooltip?: boolean | undefined;
    /** defaults to 1 */
    skin?: EmojiSkin | undefined;
    /** defaults to 64 */
    sheetSize?: EmojiSheetSize | undefined;
    /** defaults to 52 */
    sheetColumns?: number | undefined;
    /** defaults to 52 */
    sheetRows?: number | undefined;
    /** defaults to 'apple' */
    set?: EmojiSet | undefined;
    size: number;
    emoji: string | EmojiData;
    html?: boolean | undefined;
  }

  export type CategoryName =
    | 'search'
    | 'recent'
    | 'people'
    | 'nature'
    | 'foods'
    | 'activity'
    | 'places'
    | 'objects'
    | 'symbols'
    | 'flags'
    | 'custom';

  export interface I18n {
    search: string;
    categories: Record<CategoryName, string>;
    notfound: string;
    skintext: string;
  }

  export type PartialI18n = Partial<
    Pick<I18n, 'search' | 'notfound'> & {
      categories: Partial<I18n['categories']>;
    }
  >;

  export interface CustomIcons {
    categories: Record<CategoryName, () => React.ReactNode>;
  }

  export interface PickerProps {
    /** NOTE: default is not preventable */
    onClick?(emoji: EmojiData, e: MouseEvent<HTMLElement>): void;
    onSelect?(emoji: EmojiData): void;
    onSkinChange?(skin: EmojiSkin): void;
    perLine?: number | undefined;
    emojiSize?: number | undefined;
    i18n?: PartialI18n | undefined;
    style?: CSSProperties | undefined;
    title?: string | undefined;
    theme?: 'auto' | 'light' | 'dark' | undefined;
    emoji?: string | undefined;
    color?: string | undefined;
    set?: EmojiSet | undefined;
    skin?: EmojiSkin | undefined;
    defaultSkin?: EmojiSkin | undefined;
    native?: boolean | undefined;
    backgroundImageFn?: BackgroundImageFn | undefined;
    sheetSize?: EmojiSheetSize | undefined;
    sheetColumns?: number;
    sheetRows?: number;
    emojisToShowFilter?(emoji: EmojiData): boolean;
    showPreview?: boolean | undefined;
    showSkinTones?: boolean | undefined;
    emojiTooltip?: boolean | undefined;
    include?: CategoryName[] | undefined;
    exclude?: CategoryName[] | undefined;
    recent?: string[] | undefined;
    autoFocus?: boolean | undefined;
    /** NOTE: custom emoji are copied into a singleton object on every new mount */
    custom?: CustomEmoji[] | undefined;
    skinEmoji?: string | undefined;
    notFound?(): Component;
    notFoundEmoji?: string | undefined;
    icons?: CustomIcons | undefined;
    enableFrequentEmojiSort?: boolean | undefined;
    useButton?: boolean | undefined;
  }
}

declare module 'emoji-mart/dist-es/components/emoji/nimble-emoji' {
  import type { FC } from 'react';

  import type { Data, EmojiProps } from 'emoji-mart';

  export interface NimbleEmojiProps extends EmojiProps {
    data: Data;
  }

  const NimbleEmoji: FC<NimbleEmojiProps>;
  export default NimbleEmoji;
}

declare module 'emoji-mart/dist-es/components/picker/nimble-picker' {
  import type { PureComponent } from 'react';

  import type { Data, PickerProps } from 'emoji-mart';

  export interface NimblePickerProps extends PickerProps {
    data: Data;
  }

  export default class NimblePicker extends PureComponent<NimblePickerProps> {}
}
