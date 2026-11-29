import { toHiragana } from "wanakana";

/**
 * A text folded for comparison, as the server folds it (`tokuly_core::text::fold`;
 * both are tested with `folding.json`): compatibility forms unified (NFKC:
 * full-width `ＡＢＣ` = `ABC`, half-width `ﾈｺ` = `ネコ`), lowercase, and katakana read
 * as hiragana (wanakana: `ネコ` = `ねこ`; romaji and `ー` stay).
 */
export function fold(text: string): string {
  const lower = text.normalize("NFKC").toLowerCase();
  // ヷ..ヺ: wanakana and the server's wana_kana do not convert them alike; kept as written.
  return lower
    .split(/([ヷ-ヺ])/u)
    .map((part, index) =>
      index % 2 === 1 ? part : toHiragana(part, { passRomaji: true, convertLongVowelMark: false }),
    )
    .join("");
}
