import type { common } from "@tokuly/api";
import type { Card } from "@tokuly/miniapp/protocol";
import { Check } from "lucide-react-native";
import { type ReactNode, useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { Pressable, ScrollView, Text, View } from "react-native";
import { Avatar } from "#/components/avatar";
import { Button } from "#/components/button";
import { Spinner } from "#/components/page";
import { Sheet } from "#/components/sheet";
import { TextField } from "#/components/text-field";
import { useFriends } from "#/features/friends/data";
import { useTheme } from "#/lib/theme";
import { type dev, localized, useUnshareable } from "./api";
import { useArmed } from "./armed";
import { AppIcon } from "./parts";

/**
 * A sheet rising from the bottom over the mini app. A tap outside it or the
 * back button is the sheet's "no" (`onClose`), except while what the person
 * said yes to is on its way (`busy`).
 */
function MiniAppSheet({
  visible,
  testID,
  title,
  lead,
  onClose,
  busy = false,
  footer,
  children,
}: {
  visible: boolean;
  testID: string;
  title: string;
  lead: string;
  onClose(): void;
  busy?: boolean;
  footer: ReactNode;
  children: ReactNode;
}) {
  const close = () => {
    if (!busy) onClose();
  };
  return (
    <Sheet visible={visible} onClose={close} dismissible={!busy} testID={testID}>
      <View className="max-h-[680px] flex-shrink gap-3 px-3 pt-1">
        <Text className="text-xl font-black text-ink">{title}</Text>
        <Text className="-mt-1 text-sm leading-5 text-ink-soft">{lead}</Text>
        {children}
        {/* Mounted with the sheet: the buttons' arming counts from when they appear. */}
        {visible && footer}
      </View>
    </Sheet>
  );
}

/** Who is asking: the mini app's icon and name, its developer and origin. */
function Asker({ miniApp }: { miniApp: dev.MiniApp }) {
  const { t } = useTranslation("mobile");
  return (
    <View className="flex-row items-center gap-3">
      <AppIcon icon={miniApp.icon} name={miniApp.name} size={48} />
      <View className="min-w-0 flex-1">
        <Text numberOfLines={1} className="font-black text-ink">
          {miniApp.name}
        </Text>
        <Text numberOfLines={1} className="text-sm text-ink-soft">
          {t("miniApps.byline", { handle: miniApp.developer?.handle ?? "" })} · {miniApp.origin}
        </Text>
      </View>
    </View>
  );
}

/**
 * The once-per-mini-app question: who is asking and every scope the approved
 * manifest asks for, in the catalogue's words. "Allow" is armed
 * (`useArmed`); closing the sheet is "not now", until "Allow" was pressed.
 */
export function ConsentSheet({
  visible,
  miniApp,
  busy,
  onAllow,
  onDeny,
}: {
  visible: boolean;
  miniApp: dev.MiniApp;
  /** The grant is on its way. */
  busy: boolean;
  onAllow(): void;
  onDeny(): void;
}) {
  const { t } = useTranslation("mobile");
  const { colors } = useTheme();
  return (
    <MiniAppSheet
      visible={visible}
      testID="mini-app-consent"
      title={t("miniApps.consent.title", { name: miniApp.name })}
      lead={t("miniApps.consent.lead")}
      onClose={onDeny}
      busy={busy}
      footer={
        <View className="gap-2">
          <ArmedButton testID="mini-app-allow" busy={busy} onPress={onAllow}>
            {t("miniApps.consent.allow")}
          </ArmedButton>
          <Button testID="mini-app-deny" variant="secondary" block disabled={busy} onPress={onDeny}>
            {t("miniApps.consent.deny")}
          </Button>
        </View>
      }
    >
      <Asker miniApp={miniApp} />
      <View className="gap-2" testID="mini-app-scopes">
        {miniApp.scopes.map((scope) => (
          <View key={scope.scope} className="flex-row gap-2.5 rounded-2xl bg-surface-2 px-3.5 py-3">
            <Check size={16} strokeWidth={3} color={colors.brand} />
            <Text className="flex-1 text-sm font-bold leading-5 text-ink">
              {localized(scope.description)}
            </Text>
          </View>
        ))}
      </View>
      <Text className="text-xs leading-4 text-ink-faint">{t("miniApps.consent.revokeHint")}</Text>
    </MiniAppSheet>
  );
}

/**
 * The person picks up to `max` friends; only those are handed to the mini
 * app. Friends who cannot be (minors) are listed, but not offered.
 */
export function FriendsSheet({
  visible,
  miniAppName,
  max,
  onPick,
  onCancel,
}: {
  visible: boolean;
  miniAppName: string;
  max: number;
  onPick(friends: common.UserSummary[]): Promise<void>;
  onCancel(): void;
}) {
  const { t } = useTranslation("mobile");
  const { colors } = useTheme();
  const [query, setQuery] = useState("");
  const [picked, setPicked] = useState<common.UserSummary[]>([]);
  useEffect(() => {
    if (visible) {
      setPicked([]);
      setQuery("");
    }
  }, [visible]);
  const friends = useFriends(query.trim());
  const people = (friends.data?.friends ?? []).flatMap((friend) =>
    friend.user ? [friend.user] : [],
  );
  const unshareable = useUnshareable(
    people.map((user) => user.id),
    visible,
  );
  const full = picked.length >= max;
  const toggle = (user: common.UserSummary) =>
    setPicked(
      picked.some((other) => other.id === user.id)
        ? picked.filter((other) => other.id !== user.id)
        : full
          ? picked
          : [...picked, user],
    );
  return (
    <MiniAppSheet
      visible={visible}
      testID="mini-app-friends"
      title={t("miniApps.friends.title")}
      lead={t("miniApps.friends.lead", { name: miniAppName, max })}
      onClose={onCancel}
      footer={
        <ArmedButton
          testID="mini-app-give"
          disabled={picked.length === 0}
          onPress={() => void onPick(picked)}
        >
          {t("miniApps.friends.give", { count: picked.length })}
        </ArmedButton>
      }
    >
      <TextField
        testID="mini-app-friend-search"
        label={t("miniApps.friends.search")}
        value={query}
        onChangeText={setQuery}
        autoCapitalize="none"
      />
      <ScrollView className="max-h-72" keyboardShouldPersistTaps="handled">
        {friends.isPending ? (
          <Spinner />
        ) : people.length === 0 ? (
          <Text className="py-6 text-center text-sm text-ink-soft">
            {query ? t("miniApps.friends.noMatch") : t("miniApps.friends.none")}
          </Text>
        ) : (
          people.map((user) => {
            const selected = picked.some((other) => other.id === user.id);
            const held = unshareable.data?.has(user.id) ?? false;
            const disabled = held || (!selected && full);
            return (
              <Pressable
                key={user.id}
                testID={`mini-app-friend-${user.handle}`}
                accessibilityRole="checkbox"
                accessibilityState={{ checked: selected, disabled }}
                disabled={disabled}
                onPress={() => toggle(user)}
                className={`flex-row items-center gap-3 rounded-2xl px-3 py-2 ${selected ? "bg-brand-soft" : ""} ${disabled ? "opacity-50" : ""}`}
              >
                <Avatar user={user} size="sm" />
                <View className="flex-1">
                  <Text numberOfLines={1} className="font-black text-ink">
                    {user.displayName || `@${user.handle}`}
                  </Text>
                  <Text numberOfLines={1} className="text-xs text-ink-soft">
                    {held ? t("miniApps.friends.unavailable") : `@${user.handle}`}
                  </Text>
                </View>
                {selected && <Check size={20} color={colors.brand} />}
              </Pressable>
            );
          })
        )}
      </ScrollView>
    </MiniAppSheet>
  );
}

/**
 * What the mini app wants to post, as it will look, and the conversation it
 * goes to. "Send" waits until that name is there, and is armed from then;
 * once pressed, the sheet stays until the card is sent or failed.
 */
export function ShareSheet({
  visible,
  miniApp,
  card,
  to,
  busy,
  onShare,
  onCancel,
}: {
  visible: boolean;
  miniApp: dev.MiniApp;
  card: Card | undefined;
  /** The conversation's name; empty until it is known. */
  to: string;
  /** The card is on its way. */
  busy: boolean;
  onShare(): void;
  onCancel(): void;
}) {
  const { t } = useTranslation("mobile");
  return (
    <MiniAppSheet
      visible={visible}
      testID="mini-app-share"
      title={t("miniApps.share.title")}
      lead={t("miniApps.share.lead", { name: miniApp.name, to: to || "…" })}
      onClose={onCancel}
      busy={busy}
      footer={
        <ArmedButton
          key={to ? "named" : "unnamed"}
          testID="mini-app-send"
          disabled={!to}
          busy={busy}
          onPress={onShare}
        >
          {t("miniApps.share.send")}
        </ArmedButton>
      }
    >
      {card && (
        <View className="gap-1 rounded-3xl bg-brand px-3.5 py-2.5" testID="mini-app-share-preview">
          <Text className="font-black text-on-brand">{card.title}</Text>
          {card.text ? <Text className="text-sm text-on-brand">{card.text}</Text> : null}
          <View className="mt-1 flex-row items-center gap-2 rounded-2xl border-2 border-on-brand/30 bg-on-brand/10 p-2">
            <AppIcon icon={miniApp.icon} name={miniApp.name} size={28} />
            <Text numberOfLines={1} className="flex-1 text-sm font-black text-on-brand">
              {miniApp.name}
            </Text>
          </View>
        </View>
      )}
    </MiniAppSheet>
  );
}

/** A button that hands something over: armed, and busy while what it handed over is on its way. */
function ArmedButton({
  testID,
  disabled = false,
  busy = false,
  onPress,
  children,
}: {
  testID: string;
  disabled?: boolean;
  busy?: boolean;
  onPress(): void;
  children: string;
}) {
  const armed = useArmed();
  return (
    <Button
      testID={testID}
      size="lg"
      block
      disabled={disabled || !armed}
      loading={busy}
      onPress={onPress}
    >
      {children}
    </Button>
  );
}
