import { useInfiniteQuery } from "@tanstack/react-query";
import { miniAppQueries } from "@tokuly/core/miniapps";
import { Search } from "lucide-react-native";
import { useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import {
  FlatList,
  Modal,
  Pressable,
  Text,
  TextInput,
  useWindowDimensions,
  View,
} from "react-native";
import { useSafeAreaInsets } from "react-native-safe-area-context";
import { useDebounce } from "use-debounce";
import { Spinner } from "#/components/page";
import { useTheme } from "#/lib/theme";
import { type dev, miniAppClient } from "./api";
import { AppIcon } from "./parts";

/**
 * The store as a chat's picker, from the bottom of the screen: approved mini
 * apps, newest first, searched by name. A tap hands the mini app to `onPick`
 * (the chat sends its card) and closes the sheet.
 */
export function MiniAppPicker({
  visible,
  onPick,
  onClose,
}: {
  visible: boolean;
  onPick(miniApp: dev.MiniApp): void;
  onClose(): void;
}) {
  const { t } = useTranslation("mobile");
  const { colors } = useTheme();
  const insets = useSafeAreaInsets();
  const { height } = useWindowDimensions();
  const [text, setText] = useState("");
  const [query] = useDebounce(text.trim(), 300);
  // A second tap before the sheet is gone would send the card twice: one pick per opening.
  const picked = useRef(false);
  useEffect(() => {
    if (visible) picked.current = false;
    else setText("");
  }, [visible]);
  const results = useInfiniteQuery({
    ...miniAppQueries.store(miniAppClient, query),
    enabled: visible,
  });
  const miniApps = results.data?.pages.flatMap((page) => page.miniApps) ?? [];
  const pick = (miniApp: dev.MiniApp) => {
    if (picked.current) return;
    picked.current = true;
    onPick(miniApp);
  };

  return (
    <Modal visible={visible} transparent animationType="slide" onRequestClose={onClose}>
      <Pressable accessibilityRole="none" className="flex-1 bg-black/40" onPress={onClose} />
      <View
        testID="mini-app-picker"
        className="gap-3 rounded-t-3xl bg-surface px-4 pt-4"
        style={{ height: Math.round(height * 0.6), paddingBottom: insets.bottom }}
      >
        <Text className="text-lg font-black text-ink">{t("miniApps.store.title")}</Text>
        <Text className="text-sm text-ink-soft">{t("miniApps.store.lead")}</Text>
        <View className="h-11 flex-row items-center gap-2 rounded-full bg-surface-2 px-4">
          <Search size={16} color={colors["ink-faint"]} />
          <TextInput
            testID="mini-app-search"
            accessibilityLabel={t("miniApps.store.search")}
            placeholder={t("miniApps.store.search")}
            placeholderTextColor={colors["ink-faint"]}
            value={text}
            onChangeText={setText}
            maxLength={50}
            autoCorrect={false}
            className="flex-1 text-base text-ink"
          />
        </View>
        {results.isPending ? (
          <Spinner />
        ) : results.isError ? (
          <Text className="py-8 text-center text-sm text-danger">{t("miniApps.store.failed")}</Text>
        ) : (
          <FlatList
            data={miniApps}
            keyExtractor={(miniApp) => miniApp.appId}
            keyboardShouldPersistTaps="handled"
            onEndReached={() => {
              if (results.hasNextPage && !results.isFetchingNextPage) void results.fetchNextPage();
            }}
            ListEmptyComponent={
              <Text className="py-8 text-center text-sm font-bold text-ink-soft">
                {query ? t("miniApps.store.noMatch") : t("miniApps.store.empty")}
              </Text>
            }
            ListFooterComponent={results.isFetchingNextPage ? <Spinner /> : undefined}
            renderItem={({ item: miniApp }) => (
              <Pressable
                testID="mini-app-store-item"
                accessibilityRole="button"
                accessibilityLabel={miniApp.name}
                onPress={() => pick(miniApp)}
                className="flex-row items-center gap-3 rounded-2xl p-2 active:bg-surface-2"
              >
                <AppIcon icon={miniApp.icon} name={miniApp.name} />
                <View className="min-w-0 flex-1">
                  <Text numberOfLines={1} className="text-base font-black text-ink">
                    {miniApp.name}
                  </Text>
                  <Text numberOfLines={1} className="text-xs text-ink-soft">
                    {t("miniApps.byline", { handle: miniApp.developer?.handle ?? "" })}
                  </Text>
                </View>
              </Pressable>
            )}
          />
        )}
      </View>
    </Modal>
  );
}
