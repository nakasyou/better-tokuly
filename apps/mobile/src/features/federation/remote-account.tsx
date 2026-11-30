import { useQueryClient } from "@tanstack/react-query";
import { type Api, common, engagement, federation } from "@tokuly/api";
import { federationKeys, followStateText, hostOfAddress } from "@tokuly/core/federation";
import { Image } from "expo-image";
import { router } from "expo-router";
import { useState } from "react";
import { useTranslation } from "react-i18next";
import { Alert, Linking, Pressable, Text, View } from "react-native";
import { ActionSheet } from "#/components/action-sheet";
import { Avatar } from "#/components/avatar";
import { Button } from "#/components/button";
import { currentAccount, isActive } from "#/features/session/account";
import { errorMessage } from "#/lib/errors";
import { remoteEmojiText } from "./remote-emoji-text";

const service = (from: Api) => from.service(federation.FederationService);

const { ReportCategory } = engagement;
/** The categories offered for an account elsewhere; their names are `federation:report.categories.<key>`. */
const REPORT_CATEGORIES = [
  ["SPAM", ReportCategory.SPAM],
  ["HARASSMENT", ReportCategory.HARASSMENT],
  ["HATE", ReportCategory.HATE],
  ["SEXUAL", ReportCategory.SEXUAL],
  ["VIOLENCE", ReportCategory.VIOLENCE],
  ["ILLEGAL", ReportCategory.ILLEGAL],
  ["OTHER", ReportCategory.OTHER],
] as const;

/** The profile of an account elsewhere (`/fediverse/<address>`). */
export const openRemoteProfile = (address: string) =>
  router.push(`/fediverse/${encodeURIComponent(address)}`);

/**
 * What an account elsewhere looks like next to ours: its avatar as this
 * server serves it (the image proxy, never loaded from the other server),
 * or its initial when it has none.
 */
const asUser = (account: federation.RemoteAccount) => ({
  id: account.actorUrl,
  handle: account.address.replace(/^@/, ""),
  displayName: account.displayName || account.address,
  deleted: false,
  avatar: account.avatar,
});

/**
 * An account on another server: its name, address and profile text, the
 * caller's follow and block. `compact`: a row of a list that opens the
 * profile. Every change is sent as the account that pressed.
 */
export function RemoteAccountView({
  account,
  compact,
}: {
  account: federation.RemoteAccount;
  compact?: boolean;
}) {
  const { t } = useTranslation("federation");
  const query = useQueryClient();
  const [busy, setBusy] = useState(false);
  const following = account.followState !== federation.RemoteFollowState.UNSPECIFIED;

  /** Sends one change as the account that pressed; `send` says what changed. */
  const act = async (
    send: (client: ReturnType<typeof service>) => Promise<Partial<federation.RemoteAccount>>,
    done: string,
  ) => {
    const signedIn = currentAccount();
    if (!signedIn) return;
    setBusy(true);
    try {
      const next = await send(service(signedIn.api));
      if (!isActive(signedIn)) return;
      for (const key of [
        federationKeys.account(account.address),
        federationKeys.account(account.actorUrl),
      ])
        query.setQueryData(key, (old: federation.LookUpRemoteAccountResponse | undefined) =>
          old?.account ? { ...old, account: { ...old.account, ...next } } : old,
        );
      void query.invalidateQueries({ queryKey: federationKeys.following });
      void query.invalidateQueries({ queryKey: federationKeys.settings });
      void query.invalidateQueries({ queryKey: federationKeys.hiddenServers });
      Alert.alert(done);
    } catch (error) {
      if (isActive(signedIn)) Alert.alert(errorMessage(error, { namespace: "federation" }));
    } finally {
      if (isActive(signedIn)) setBusy(false);
    }
  };
  const actorUrl = account.actorUrl;
  const none = federation.RemoteFollowState.UNSPECIFIED;
  const follow = () =>
    act(async (client) => {
      const answer = await client.followRemoteAccount({ actorUrl });
      return { followState: answer.account?.followState };
    }, t("account.followed"));
  const unfollow = () =>
    act(async (client) => {
      await client.unfollowRemoteAccount({ actorUrl });
      return { followState: none };
    }, t("account.unfollowed"));
  const unblock = () =>
    act(async (client) => {
      await client.unblockRemoteAccount({ actorUrl });
      return { blocked: false };
    }, t("account.unblockedToast"));
  const host = hostOfAddress(account.address);
  const hideServer = () =>
    Alert.alert(t("servers.hideTitle", { host }), t("servers.hideBody"), [
      { text: t("common:actions.cancel"), style: "cancel" },
      {
        text: t("servers.hide"),
        onPress: () =>
          void act(
            async (client) => {
              await client.hideRemoteServer({ host });
              return { serverHidden: true };
            },
            t("servers.hidden", { host }),
          ),
      },
    ]);
  const showServer = () =>
    act(
      async (client) => {
        await client.unhideRemoteServer({ host });
        return { serverHidden: false };
      },
      t("servers.shown", { host }),
    );
  const [reporting, setReporting] = useState(false);
  /** Reports the account to the moderation team, as the account that pressed. */
  const report = async (category: engagement.ReportCategory) => {
    const signedIn = currentAccount();
    if (!signedIn) return;
    try {
      await signedIn.api.service(engagement.ReportService).createReport({
        subject: { type: common.SubjectType.REMOTE_ACCOUNT, id: account.id },
        category,
        text: "",
      });
      if (isActive(signedIn)) Alert.alert(t("report.sent"));
    } catch (error) {
      if (isActive(signedIn)) Alert.alert(errorMessage(error, { namespace: "federation" }));
    }
  };
  const block = () =>
    Alert.alert(t("account.blockTitle", { address: account.address }), t("account.blockBody"), [
      { text: t("common:actions.cancel"), style: "cancel" },
      {
        text: t("account.block"),
        style: "destructive",
        onPress: () =>
          void act(async (client) => {
            await client.blockRemoteAccount({ actorUrl });
            return { blocked: true, followState: none };
          }, t("account.blockedToast")),
      },
    ]);

  const followButton = account.blocked ? (
    <Button
      testID="remote-unblock"
      variant="secondary"
      size="sm"
      disabled={busy}
      onPress={() => void unblock()}
    >
      {t("account.unblock")}
    </Button>
  ) : following ? (
    <Button
      testID="remote-unfollow"
      variant="secondary"
      size="sm"
      disabled={busy}
      onPress={() => void unfollow()}
      accessibilityLabel={t("account.unfollow")}
    >
      {t(followStateText(account.followState))}
    </Button>
  ) : (
    <Button testID="remote-follow" size="sm" disabled={busy} onPress={() => void follow()}>
      {t("account.follow")}
    </Button>
  );
  const names = (
    <View className="min-w-0 flex-1">
      <Text className="font-black text-ink" numberOfLines={1}>
        {remoteEmojiText(account.displayName || account.address, account.emojis, 16)}
        {account.bot ? `  🤖 ${t("account.bot")}` : ""}
      </Text>
      <Text className="text-sm text-ink-soft" numberOfLines={1}>
        🌐 {account.address}
      </Text>
    </View>
  );

  if (compact)
    return (
      <Pressable
        testID="remote-account"
        accessibilityRole="link"
        onPress={() => openRemoteProfile(account.address)}
        className="flex-row items-center gap-3 px-4 py-3 active:bg-surface-2"
      >
        <Avatar user={asUser(account)} size="md" />
        {names}
        {followButton}
      </Pressable>
    );

  return (
    <View testID="remote-account" className="gap-3 p-4">
      {account.header?.url ? (
        // Served by this server (the image proxy), like the avatar.
        <Image
          source={account.header.url}
          contentFit="cover"
          accessibilityIgnoresInvertColors
          style={{ height: 112, borderRadius: 16 }}
        />
      ) : null}
      <View className="flex-row items-center gap-3">
        <Avatar user={asUser(account)} size="lg" />
        {names}
      </View>
      {account.summary ? (
        <Text className="text-sm text-ink">
          {remoteEmojiText(account.summary, account.emojis, 14)}
        </Text>
      ) : null}
      {account.fields.length > 0 ? (
        <View testID="remote-fields" className="gap-1.5 rounded-2xl bg-surface-2 px-3 py-2.5">
          {account.fields.map((field, index) => (
            <View key={index} className="flex-row gap-3">
              <Text className="text-sm font-bold text-ink-soft">
                {remoteEmojiText(field.name, account.emojis, 14)}
              </Text>
              <Text className="flex-1 text-sm text-ink">
                {remoteEmojiText(field.value, account.emojis, 14)}
              </Text>
            </View>
          ))}
        </View>
      ) : null}
      <View className="flex-row flex-wrap items-center gap-2">
        {followButton}
        {account.blocked ? (
          <Text className="text-sm font-bold text-danger">{t("account.blocked")}</Text>
        ) : (
          <Button testID="remote-block" variant="ghost" size="sm" disabled={busy} onPress={block}>
            {t("account.block")}
          </Button>
        )}
      </View>
      {account.id ? (
        <Pressable
          testID="remote-report"
          accessibilityRole="button"
          onPress={() => setReporting(true)}
          className="self-start"
        >
          <Text className="text-sm font-bold text-ink-faint">⚑ {t("account.report")}</Text>
        </Pressable>
      ) : null}
      <ActionSheet
        visible={reporting}
        title={t("report.title")}
        onClose={() => setReporting(false)}
        actions={REPORT_CATEGORIES.map(([key, category]) => ({
          key,
          label: t(`report.categories.${key}`),
          onPress: () => void report(category),
        }))}
      />
      {account.profileUrl ? (
        <Pressable
          accessibilityRole="link"
          onPress={() => void Linking.openURL(account.profileUrl)}
        >
          <Text className="text-sm font-bold text-brand">{t("account.openOnServer")} ↗</Text>
        </Pressable>
      ) : null}
      {!account.blocked && <Text className="text-xs text-ink-soft">{t("account.postsHint")}</Text>}
      <View className="flex-row flex-wrap items-center gap-2 border-t border-line pt-3">
        {account.serverHidden ? (
          <Text className="text-sm font-bold text-ink-soft">🙈 {t("servers.hiddenBadge")}</Text>
        ) : null}
        <Button
          testID="remote-hide-server"
          variant="ghost"
          size="sm"
          disabled={busy}
          onPress={() => (account.serverHidden ? void showServer() : hideServer())}
        >
          {account.serverHidden ? t("servers.unhide") : t("servers.hide")}
        </Button>
      </View>
    </View>
  );
}
