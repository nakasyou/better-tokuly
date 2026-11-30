import { chat } from "@tokuly/api";
import { type LinkedMiniApp, tokenize } from "@tokuly/core/chat";
import { type MiniAppLink, miniAppLinkAlone, readMiniAppLink } from "@tokuly/core/miniapps";
import { router } from "expo-router";
import { Sparkles } from "lucide-react-native";
import type { ReactNode } from "react";
import { useTranslation } from "react-i18next";
import { Pressable, Text, View } from "react-native";
import { WEB_URL } from "#/lib/config";
import { useTheme } from "#/lib/theme";
import { useMiniApp } from "./api";
import { AppIcon } from "./parts";

/** The mini app a link in a message opens, if it is a link to one on this server. */
export function miniAppLinkOf(href: string): MiniAppLink | undefined {
  return readMiniAppLink(href, WEB_URL);
}

/** The mini app a message is nothing but the link of: its card stands for the whole message. */
export function miniAppAlone(text: string): MiniAppLink | undefined {
  return miniAppLinkAlone(text, WEB_URL);
}

/**
 * The mini app a message is nothing but the link of, as a chat list's preview
 * names it (`previewText`): its name, "" while it loads. Nothing for any
 * other message, and for a link whose app cannot be opened (the bubble shows
 * the address then, and so does the list).
 */
export function useLinkedMiniApp(message: chat.Message | undefined): LinkedMiniApp | undefined {
  const link =
    message?.kind === chat.MessageKind.TEXT && !message.deleted
      ? miniAppAlone(message.text)
      : undefined;
  const query = useMiniApp(link?.appId ?? "");
  if (!link) return undefined;
  const miniApp = query.data?.miniApp;
  if (miniApp) return { name: miniApp.name };
  return query.isPending ? { name: "" } : undefined;
}

/** Opens a mini app; with the conversation it was opened from, it can share a card back. */
export function openMiniApp(link: MiniAppLink, conversationId?: string): void {
  router.push({
    pathname: "/miniapps/[id]",
    params: {
      id: link.appId,
      ...(link.path ? { p: link.path } : {}),
      ...(conversationId ? { c: conversationId } : {}),
    },
  });
}

/**
 * The card under a message that links to a mini app: its icon and name and
 * a button that opens it with this conversation. Nothing while it loads, or
 * when it cannot be opened (not approved, taken down): the link stays.
 */
export function MessageMiniAppCard({ message, mine }: { message: chat.Message; mine: boolean }) {
  const link = tokenize(message.text, [], false)
    .flatMap((token) => (token.type === "link" ? [token.href] : []))
    .map(miniAppLinkOf)
    .find((found) => found !== undefined);
  if (!link) return null;
  return <MiniAppCard link={link} conversationId={message.conversationId} mine={mine} />;
}

/**
 * A mini app's card: its icon and name (two lines at most) and, under them,
 * a button that opens it with `conversationId`. While it loads,
 * and when it cannot be opened, `fallback` stands in its place.
 */
export function MiniAppCard({
  link,
  conversationId,
  mine,
  fallback = null,
}: {
  link: MiniAppLink;
  conversationId: string;
  mine: boolean;
  fallback?: ReactNode;
}) {
  const { t } = useTranslation("mobile");
  const { colors } = useTheme();
  const miniApp = useMiniApp(link.appId).data?.miniApp;
  if (!miniApp) return fallback;
  return (
    <Pressable
      testID="mini-app-card"
      accessibilityRole="button"
      accessibilityLabel={`${miniApp.name} ${t("miniApps.card.open")}`}
      onPress={() => openMiniApp(link, conversationId)}
      className={`mt-1 w-64 gap-2.5 rounded-2xl border-2 p-2.5 ${
        mine ? "border-on-brand/30 bg-on-brand/10" : "border-line bg-bg"
      }`}
    >
      {/* The name has the card's width (two lines at most); the button goes under it. */}
      <View className="flex-row items-center gap-3">
        <AppIcon icon={miniApp.icon} name={miniApp.name} />
        <View className="min-w-0 flex-1">
          <View className="flex-row items-center gap-1">
            <Sparkles size={12} color={mine ? colors["on-brand"] : colors["ink-faint"]} />
            <Text className={`text-[11px] font-bold ${mine ? "text-on-brand" : "text-ink-faint"}`}>
              {t("miniApps.card.label")}
            </Text>
          </View>
          <Text numberOfLines={2} className={`font-black ${mine ? "text-on-brand" : "text-ink"}`}>
            {miniApp.name}
          </Text>
        </View>
      </View>
      <View className={`items-center rounded-full py-1.5 ${mine ? "bg-on-brand" : "bg-brand"}`}>
        <Text className={`text-sm font-black ${mine ? "text-brand-strong" : "text-on-brand"}`}>
          {t("miniApps.card.open")}
        </Text>
      </View>
    </Pressable>
  );
}
