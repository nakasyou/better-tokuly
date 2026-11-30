import {
  type Catalog,
  customChoice,
  type EmojiChoice,
  findEmoji,
  searchEmoji,
  type UnicodeTable,
  unicodeChoice,
} from "@tokuly/core/emoji";
import { Search, X } from "lucide-react-native";
import { useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import { FlatList, Pressable, Text, TextInput, useWindowDimensions, View } from "react-native";
import { EmptyState, Spinner } from "#/components/page";
import { Sheet } from "#/components/sheet";
import { useTheme } from "#/lib/theme";
import { useCatalog } from "./catalog";
import { NS, useDeck, useRecentEmoji } from "./data";
import { EmojiImage } from "./emoji-image";
import { useUnicodeTable } from "./unicode";

const COLUMNS = 7;

type Line = { key: string; title: string } | { key: string; emojis: EmojiChoice[] };

const rows = (key: string, emojis: EmojiChoice[]): Line[] =>
  Array.from({ length: Math.ceil(emojis.length / COLUMNS) }, (_, index) => ({
    key: `${key}:${index}`,
    emojis: emojis.slice(index * COLUMNS, index * COLUMNS + COLUMNS),
  }));

/**
 * The picker items (`:name:` or the character) that can be shown, in their
 * order: custom ones in the catalogue, Unicode ones when `unicode` is given.
 */
function choicesOf(
  catalog: Catalog,
  unicode: UnicodeTable | undefined,
  items: { emoji: string }[] | undefined,
): EmojiChoice[] {
  return (items ?? []).flatMap((item): EmojiChoice[] => {
    if (item.emoji.startsWith(":")) {
      const found = findEmoji(catalog, item.emoji);
      return found ? [customChoice(found)] : [];
    }
    const found = unicode?.all.find((entry) => entry.emoji === item.emoji);
    return found ? [unicodeChoice(found)] : [];
  });
}

/**
 * The emoji to choose from: a search by name and word (Japanese and
 * English), or the deck, the ones used last and every category. Custom emoji
 * always; with `unicode`, the Unicode ones too (CLDR's groups, after the
 * custom categories). `onPick` gets the tapped one.
 */
export function EmojiPanel({
  unicode: withUnicode = false,
  onPick,
}: {
  unicode?: boolean;
  onPick(choice: EmojiChoice): void;
}) {
  const { t } = useTranslation(NS);
  const { colors } = useTheme();
  const catalog = useCatalog();
  const unicode = useUnicodeTable(withUnicode);
  const deck = useDeck();
  const recent = useRecentEmoji();
  const [query, setQuery] = useState("");

  const lines = useMemo((): Line[] => {
    if (query.trim()) {
      const found = searchEmoji(query, catalog.emojis, unicode?.all ?? []);
      return found.length > 0 ? rows("found", found) : [];
    }
    const sections: Line[] = [];
    const add = (key: string, title: string, emojis: EmojiChoice[]) => {
      if (emojis.length === 0) return;
      sections.push({ key: `${key}:title`, title }, ...rows(key, emojis));
    };
    add("deck", t("picker.deck"), choicesOf(catalog, unicode, deck.data?.items));
    add("recent", t("picker.recent"), choicesOf(catalog, unicode, recent.data));
    const byCategory = new Map<string, EmojiChoice[]>();
    for (const entry of catalog.emojis)
      byCategory.set(entry.category, [
        ...(byCategory.get(entry.category) ?? []),
        customChoice(entry),
      ]);
    const customs = (category: string) => byCategory.get(category) ?? [];
    for (const category of catalog.categories)
      add(`c-${category.name}`, category.name, customs(category.name));
    add("c-", t("picker.uncategorized"), customs(""));
    for (const group of unicode?.groups ?? [])
      add(`u-${group.key}`, group.name, group.emoji.map(unicodeChoice));
    return sections;
  }, [query, catalog, unicode, deck.data, recent.data, t]);

  return (
    <View className="flex-1">
      <View className="mx-3 mb-2 h-10 flex-row items-center gap-2 rounded-full bg-surface-2 px-3">
        <Search size={16} color={colors["ink-faint"]} />
        <TextInput
          testID="emoji-search"
          value={query}
          onChangeText={setQuery}
          placeholder={t("picker.search")}
          placeholderTextColor={colors["ink-faint"]}
          autoCapitalize="none"
          autoCorrect={false}
          className="flex-1 text-base text-ink"
        />
        {query !== "" && (
          <Pressable
            accessibilityRole="button"
            accessibilityLabel={t("picker.clear")}
            onPress={() => setQuery("")}
          >
            <X size={16} color={colors["ink-soft"]} />
          </Pressable>
        )}
      </View>
      {catalog.status !== "ready" && catalog.emojis.length === 0 && !unicode ? (
        catalog.status === "error" ? (
          <EmptyState emoji="😵" title={t("browse.error")} body={t("browse.errorBody")} />
        ) : (
          <Spinner />
        )
      ) : lines.length === 0 ? (
        <EmptyState
          emoji="🔍"
          title={query ? t("picker.noResults") : t("browse.empty")}
          body={query ? undefined : t("browse.emptyBody")}
        />
      ) : (
        <EmojiLines lines={lines} onPick={onPick} />
      )}
    </View>
  );
}

function EmojiLines({ lines, onPick }: { lines: Line[]; onPick(choice: EmojiChoice): void }) {
  const { width } = useWindowDimensions();
  const cell = Math.floor((width - 24) / COLUMNS);
  return (
    <FlatList
      data={lines}
      keyExtractor={(line) => line.key}
      keyboardShouldPersistTaps="handled"
      contentContainerClassName="px-3 pb-4"
      initialNumToRender={12}
      renderItem={({ item: line }) =>
        "title" in line ? (
          <Text className="px-1 pt-3 pb-1 text-xs font-black text-ink-soft">{line.title}</Text>
        ) : (
          <View className="flex-row">
            {line.emojis.map((choice) => (
              <Pressable
                key={choice.emoji}
                testID={`emoji-${choice.kind === "custom" ? choice.name : choice.emoji}`}
                accessibilityRole="button"
                accessibilityLabel={choice.kind === "custom" ? choice.emoji : choice.name}
                onPress={() => onPick(choice)}
                style={{ width: cell, height: cell }}
                className="items-center justify-center rounded-xl active:bg-surface-2"
              >
                {choice.kind === "custom" ? (
                  <EmojiImage entry={choice.custom} size={cell - 14} />
                ) : (
                  <Text style={{ fontSize: Math.round((cell - 14) * 0.8) }}>{choice.emoji}</Text>
                )}
              </Pressable>
            ))}
          </View>
        )
      }
    />
  );
}

/**
 * Choosing an emoji to write, custom or Unicode, from the bottom of the
 * screen; it stays open so several can be added in a row. `onPick` gets
 * `:name:` or the character.
 */
export function EmojiPicker({
  visible,
  onPick,
  onClose,
}: {
  visible: boolean;
  onPick(code: string): void;
  onClose(): void;
}) {
  const { t } = useTranslation(NS);
  const { t: tc } = useTranslation("common");
  const { height } = useWindowDimensions();
  return (
    <Sheet visible={visible} onClose={onClose} testID="emoji-picker">
      <View className="-mx-2 flex-shrink" style={{ height: Math.round(height * 0.55) }}>
        <View className="flex-row items-center justify-between px-4 pb-2">
          <Text className="text-base font-black text-ink">{t("picker.title")}</Text>
          <Pressable
            testID="emoji-picker-done"
            accessibilityRole="button"
            onPress={onClose}
            className="rounded-full bg-surface-2 px-3 py-1.5"
          >
            <Text className="text-sm font-black text-ink">{tc("actions.close")}</Text>
          </Pressable>
        </View>
        {visible && <EmojiPanel unicode onPick={(choice) => onPick(choice.emoji)} />}
      </View>
    </Sheet>
  );
}
