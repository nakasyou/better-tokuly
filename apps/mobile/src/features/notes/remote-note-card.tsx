import { engagement, type notes, toMillis } from "@tokuly/api";
import { hostOf } from "@tokuly/core/federation";
import { Image } from "expo-image";
import { memo, useState } from "react";
import { useTranslation } from "react-i18next";
import { Alert, Linking, Pressable, Text, View } from "react-native";
import { ActionSheet } from "#/components/action-sheet";
import { Avatar } from "#/components/avatar";
import { openRemoteProfile } from "#/features/federation/remote-account";
import { remoteEmojiText } from "#/features/federation/remote-emoji-text";
import { currentAccount, isActive } from "#/features/session/account";
import { errorMessage } from "#/lib/errors";
import { noteSubject } from "./actions";
import { noteAge } from "./note-card";
import { NoteRichText } from "./rich-text";

const { ReportCategory } = engagement;
const REPORT_CATEGORIES = [
  ["SPAM", ReportCategory.SPAM],
  ["HARASSMENT", ReportCategory.HARASSMENT],
  ["HATE", ReportCategory.HATE],
  ["SEXUAL", ReportCategory.SEXUAL],
  ["VIOLENCE", ReportCategory.VIOLENCE],
  ["ILLEGAL", ReportCategory.ILLEGAL],
  ["OTHER", ReportCategory.OTHER],
] as const;

/**
 * A post from another server in the following timeline: who wrote it there and
 * when, its text, the way to its own server and a report. Read-only: no
 * likes, renotes or replies, and no pictures (a line says there are some).
 */
export const RemoteNoteCard = memo(function RemoteNoteCard({ note }: { note: notes.Note }) {
  const { t } = useTranslation("federation");
  const [revealed, setRevealed] = useState(false);
  const [reporting, setReporting] = useState(false);
  const origin = note.remote;
  if (!origin) return null;
  const open = () => void Linking.openURL(origin.url);

  const report = async (category: engagement.ReportCategory) => {
    const account = currentAccount();
    if (!account) return;
    try {
      await account.api
        .service(engagement.ReportService)
        .createReport({ subject: noteSubject(note.id), category, text: "" });
      if (isActive(account)) Alert.alert(t("report.sent"));
    } catch (error) {
      if (isActive(account)) Alert.alert(errorMessage(error, { namespace: "federation" }));
    }
  };

  return (
    <View
      testID={`remote-note-${note.id}`}
      className="gap-2 border-b border-line bg-surface px-4 py-3"
    >
      <View className="flex-row gap-3">
        <Pressable
          accessibilityRole="link"
          onPress={() => openRemoteProfile(origin.address)}
          hitSlop={4}
        >
          <Avatar user={note.author} size="md" />
        </Pressable>
        <View className="min-w-0 flex-1 gap-1.5">
          <Pressable
            accessibilityRole="link"
            onPress={() => openRemoteProfile(origin.address)}
            className="flex-row items-center gap-1.5"
          >
            <Text className="shrink font-black text-ink" numberOfLines={1}>
              {remoteEmojiText(note.author?.displayName || origin.address, origin.authorEmojis, 16)}
            </Text>
            <Text className="shrink text-sm text-ink-faint" numberOfLines={1}>
              {origin.address}
            </Text>
            <Text className="ml-auto text-xs text-ink-faint">
              {noteAge(toMillis(note.createdAt))}
            </Text>
          </Pressable>
          <Text className="self-start rounded-full bg-surface-2 px-2 py-0.5 text-[11px] font-black text-ink-soft">
            🌐 {t("remote.badge")}
          </Text>
          {note.contentWarning && !revealed ? (
            <View className="gap-2 rounded-2xl bg-surface-2 p-3">
              <Text className="font-bold text-ink">
                ⚠️ {note.contentWarningText || t("remote.sensitive")}
              </Text>
              <Pressable
                accessibilityRole="button"
                onPress={() => setRevealed(true)}
                className="self-start rounded-full bg-ink px-3 py-1.5"
              >
                <Text className="text-sm font-black text-surface">{t("remote.reveal")}</Text>
              </Pressable>
            </View>
          ) : (
            <>
              <NoteRichText note={note} />
              {origin.images.length > 0 && <RemoteImages images={origin.images} onOpen={open} />}
              {origin.hasMedia && (
                <Pressable
                  accessibilityRole="link"
                  onPress={open}
                  className="rounded-2xl bg-surface-2 px-3 py-2.5"
                >
                  <Text className="text-sm font-bold text-ink-soft">🖼️ {t("remote.media")}</Text>
                </Pressable>
              )}
            </>
          )}
          <View className="flex-row items-center">
            <Pressable accessibilityRole="link" onPress={open} hitSlop={6}>
              <Text className="text-sm font-bold text-ink-soft">
                ↗ {t("remote.open")}{" "}
                <Text className="font-normal text-ink-faint">{hostOf(origin.url)}</Text>
              </Text>
            </Pressable>
            <Pressable
              testID="remote-note-report"
              accessibilityRole="button"
              onPress={() => setReporting(true)}
              hitSlop={6}
              className="ml-auto"
            >
              <Text className="text-sm font-bold text-ink-faint">⚑ {t("remote.report")}</Text>
            </Pressable>
          </View>
        </View>
      </View>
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
    </View>
  );
});

/**
 * A post's pictures, as this server serves them (re-encoded by the image
 * proxy, never loaded from the other server). A tap opens the original post.
 */
function RemoteImages({ images, onOpen }: { images: notes.RemoteImage[]; onOpen(): void }) {
  const { t } = useTranslation("federation");
  const shown = images.filter((picture) => picture.image?.url);
  return (
    <View testID="remote-images" className="flex-row flex-wrap gap-1.5 overflow-hidden rounded-2xl">
      {shown.map((picture, index) => (
        <Pressable
          key={`${picture.image?.url}-${index}`}
          accessibilityRole="imagebutton"
          // Without a description, named like the pictures of our own notes.
          accessibilityLabel={
            picture.alt || t("notes:media.open", { index: index + 1, count: shown.length })
          }
          onPress={onOpen}
          style={{ width: shown.length > 1 ? "48.5%" : "100%" }}
        >
          <Image
            source={picture.image?.url}
            contentFit="cover"
            accessibilityIgnoresInvertColors
            style={{ width: "100%", aspectRatio: shown.length > 1 ? 1 : 4 / 3, borderRadius: 12 }}
          />
        </Pressable>
      ))}
    </View>
  );
}
