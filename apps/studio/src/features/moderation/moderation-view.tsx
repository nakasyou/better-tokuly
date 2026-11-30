import { useInfiniteQuery, useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { errorReason, toMillis } from "@tokuly/api";
import { liveKeys } from "@tokuly/core/live";
import { Plus, UserMinus, X } from "lucide-react";
import { type ReactNode, useState } from "react";
import { useTranslation } from "react-i18next";
import { toast } from "sonner";
import { Button } from "#/components/button";
import { chatClient, profileClient } from "#/lib/api";
import { errorMessage } from "#/lib/errors";
import { TextInput } from "../overlays/fields";

const fail = (error: unknown) => toast.error(errorMessage(error));

/**
 * The channel's chat rules that outlast a stream: who helps moderate, who is
 * timed out or banned (and letting them back in), and the words its chats
 * refuse. Restricting someone happens on a chat line (`restrict-dialog`).
 */
export function ModerationView({ channelId }: { channelId: string }) {
  return (
    <div className="min-h-0 flex-1 overflow-y-auto p-5" data-testid="moderation">
      <div className="mx-auto flex max-w-3xl flex-col gap-4">
        <Moderators channelId={channelId} />
        <Restrictions channelId={channelId} />
        <BannedWords channelId={channelId} />
      </div>
    </div>
  );
}

function Section({ title, lead, children }: { title: string; lead: string; children: ReactNode }) {
  return (
    <section className="flex flex-col gap-3 rounded-card bg-surface p-4" aria-label={title}>
      <header>
        <h2 className="font-black">{title}</h2>
        <p className="mt-1 text-sm text-ink-soft">{lead}</p>
      </header>
      {children}
    </section>
  );
}

/** A person in a list: their name, and a second line about them. */
function Person({ name, detail, action }: { name: string; detail: string; action: ReactNode }) {
  return (
    <li className="flex items-center gap-3 py-2">
      <span className="min-w-0 flex-1">
        <span className="block truncate font-bold">{name}</span>
        <span className="block truncate text-sm text-ink-soft">{detail}</span>
      </span>
      {action}
    </li>
  );
}

/** Appoints by handle (a subscriber or a friend, the server checks), dismisses. */
function Moderators({ channelId }: { channelId: string }) {
  const { t } = useTranslation("live");
  const queryClient = useQueryClient();
  const [handle, setHandle] = useState("");
  const query = useQuery({
    queryKey: liveKeys.moderators(channelId),
    queryFn: async ({ signal }) =>
      (await chatClient().listModerators({ channelId }, { signal })).moderators,
  });
  const refresh = () => queryClient.invalidateQueries({ queryKey: liveKeys.moderators(channelId) });
  const add = useMutation({
    mutationFn: async () => {
      const wanted = handle.trim().replace(/^@/, "");
      const userId = await userIdOf(wanted);
      if (!userId) return null;
      return chatClient().addModerator({ channelId, userId });
    },
    onSuccess: (response) => {
      if (!response) {
        toast.error(t("moderation.noSuchUser"));
        return;
      }
      setHandle("");
      toast.success(t("moderation.added", { name: response.moderator?.user?.displayName ?? "" }));
      void refresh();
    },
    onError: fail,
  });
  const remove = useMutation({
    mutationFn: (userId: string) => chatClient().removeModerator({ channelId, userId }),
    onSuccess: () => {
      toast.success(t("moderation.removed"));
      void refresh();
    },
    onError: fail,
  });
  const moderators = query.data ?? [];
  return (
    <Section title={t("moderation.moderators")} lead={t("moderation.moderatorsLead")}>
      <form
        className="flex items-end gap-2"
        onSubmit={(event) => {
          event.preventDefault();
          if (handle.trim()) add.mutate();
        }}
      >
        <div className="min-w-0 flex-1">
          <TextInput
            label={t("moderation.handle")}
            placeholder="@handle"
            value={handle}
            autoCapitalize="none"
            spellCheck={false}
            onChange={(event) => setHandle(event.target.value)}
          />
        </div>
        <Button type="submit" icon={<Plus />} loading={add.isPending} disabled={!handle.trim()}>
          {t("moderation.add")}
        </Button>
      </form>
      {moderators.length > 0 ? (
        <ul className="flex flex-col" data-testid="moderators">
          {moderators.map((moderator) => (
            <Person
              key={moderator.user?.id}
              name={moderator.user?.displayName ?? ""}
              detail={`@${moderator.user?.handle ?? ""}`}
              action={
                <Button
                  variant="ghost"
                  size="sm"
                  icon={<UserMinus />}
                  loading={remove.isPending && remove.variables === moderator.user?.id}
                  onClick={() => remove.mutate(moderator.user?.id ?? "")}
                >
                  {t("moderation.remove")}
                </Button>
              }
            />
          ))}
        </ul>
      ) : (
        !query.isPending && (
          <p className="text-sm font-bold text-ink-faint">{t("moderation.noModerators")}</p>
        )
      )}
    </Section>
  );
}

/** The user behind a handle; `undefined` when there is none. */
async function userIdOf(handle: string): Promise<string | undefined> {
  try {
    const { profile } = await profileClient().getProfile({ by: { case: "handle", value: handle } });
    return profile?.user?.id;
  } catch (error) {
    if (errorReason(error) === "USER_NOT_FOUND") return undefined;
    throw error;
  }
}

/** Who is timed out or banned now, newest first, and letting them back in. */
function Restrictions({ channelId }: { channelId: string }) {
  const { t, i18n } = useTranslation("live");
  const queryClient = useQueryClient();
  const query = useInfiniteQuery({
    queryKey: liveKeys.restrictions(channelId),
    queryFn: ({ pageParam, signal }) =>
      chatClient().listChatRestrictions(
        { channelId, page: { cursor: pageParam, limit: 30 } },
        { signal },
      ),
    initialPageParam: "",
    getNextPageParam: (last) => last.page?.nextCursor || undefined,
  });
  const lift = useMutation({
    mutationFn: (userId: string) => chatClient().unrestrictChatUser({ channelId, userId }),
    onSuccess: () => {
      toast.success(t("moderation.lifted"));
      void queryClient.invalidateQueries({ queryKey: liveKeys.restrictions(channelId) });
    },
    onError: fail,
  });
  const restrictions = query.data?.pages.flatMap((page) => page.restrictions) ?? [];
  const until = (ms: number) =>
    new Date(ms).toLocaleString(i18n.language, { dateStyle: "medium", timeStyle: "short" });
  return (
    <Section title={t("moderation.restrictions")} lead={t("moderation.restrictionsLead")}>
      {restrictions.length > 0 ? (
        <ul className="flex flex-col" data-testid="restrictions">
          {restrictions.map((restriction) => (
            <Person
              key={restriction.user?.id}
              name={restriction.user?.displayName ?? ""}
              detail={[
                restriction.expiresAt
                  ? t("moderation.until", { time: until(toMillis(restriction.expiresAt)) })
                  : t("moderation.forGood"),
                restriction.reason,
              ]
                .filter(Boolean)
                .join(" · ")}
              action={
                <Button
                  variant="secondary"
                  size="sm"
                  loading={lift.isPending && lift.variables === restriction.user?.id}
                  onClick={() => lift.mutate(restriction.user?.id ?? "")}
                >
                  {t("moderation.lift")}
                </Button>
              }
            />
          ))}
        </ul>
      ) : (
        !query.isPending && (
          <p className="text-sm font-bold text-ink-faint">{t("moderation.noRestrictions")}</p>
        )
      )}
      {query.hasNextPage && (
        <Button
          variant="ghost"
          size="sm"
          className="self-center"
          loading={query.isFetchingNextPage}
          onClick={() => void query.fetchNextPage()}
        >
          {t("common:actions.more")}
        </Button>
      )}
    </Section>
  );
}

/** Words the channel's chats refuse: at most 200, each up to 30 characters. */
function BannedWords({ channelId }: { channelId: string }) {
  const { t } = useTranslation("live");
  const queryClient = useQueryClient();
  const [word, setWord] = useState("");
  const query = useQuery({
    queryKey: liveKeys.bannedWords(channelId),
    queryFn: async ({ signal }) =>
      (await chatClient().getBannedWords({ channelId }, { signal })).words,
  });
  const words = query.data ?? [];
  const save = useMutation({
    mutationFn: (next: string[]) => chatClient().setBannedWords({ channelId, words: next }),
    onSuccess: (response) => {
      queryClient.setQueryData(liveKeys.bannedWords(channelId), response.words);
      setWord("");
    },
    onError: fail,
  });
  return (
    <Section title={t("moderation.words")} lead={t("moderation.wordsLead")}>
      <form
        className="flex items-end gap-2"
        onSubmit={(event) => {
          event.preventDefault();
          const next = word.trim();
          if (next && !words.includes(next)) save.mutate([...words, next]);
        }}
      >
        <div className="min-w-0 flex-1">
          <TextInput
            label={t("moderation.word")}
            value={word}
            maxLength={30}
            onChange={(event) => setWord(event.target.value)}
          />
        </div>
        <Button
          type="submit"
          icon={<Plus />}
          loading={save.isPending}
          disabled={!word.trim() || words.length >= 200}
        >
          {t("moderation.addWord")}
        </Button>
      </form>
      {words.length > 0 ? (
        <ul className="flex flex-wrap gap-2" data-testid="banned-words">
          {words.map((existing) => (
            <li
              key={existing}
              className="flex h-9 items-center gap-1 rounded-full bg-surface-2 pr-1 pl-3 text-sm font-bold"
            >
              {existing}
              <button
                type="button"
                aria-label={t("moderation.removeWord", { word: existing })}
                disabled={save.isPending}
                onClick={() => save.mutate(words.filter((other) => other !== existing))}
                className="grid size-7 place-items-center rounded-full hover:bg-surface-3"
              >
                <X className="size-3.5" />
              </button>
            </li>
          ))}
        </ul>
      ) : (
        !query.isPending && (
          <p className="text-sm font-bold text-ink-faint">{t("moderation.noWords")}</p>
        )
      )}
    </Section>
  );
}
