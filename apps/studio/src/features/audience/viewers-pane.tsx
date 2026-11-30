import { useInfiniteQuery } from "@tanstack/react-query";
import { type common, live } from "@tokuly/api";
import { CHAT_ROLE_KEYS, liveKeys } from "@tokuly/core/live";
import { formatCount } from "@tokuly/core/video";
import { Timer } from "lucide-react";
import { useState } from "react";
import { useTranslation } from "react-i18next";
import { Button } from "#/components/button";
import { streamClient } from "#/lib/api";
import { RestrictDialog } from "../chat/restrict-dialog";

/**
 * Who is watching right now: everyone counted, the signed-in ones by name
 * with their role, and a way to time any of them out. Read again every 15
 * seconds while on air (nothing pushes the list).
 */
export function ViewersPane({ stream }: { stream: live.Stream }) {
  const { t, i18n } = useTranslation("live");
  const streamId = stream.summary?.id ?? "";
  const onAir = stream.summary?.status === live.StreamStatus.LIVE;
  const [restricting, setRestricting] = useState<common.UserSummary | null>(null);
  const query = useInfiniteQuery({
    queryKey: liveKeys.viewers(streamId),
    queryFn: ({ pageParam, signal }) =>
      streamClient().listViewers({ streamId, page: { cursor: pageParam, limit: 50 } }, { signal }),
    initialPageParam: "",
    getNextPageParam: (last) => last.page?.nextCursor || undefined,
    refetchInterval: onAir ? 15_000 : false,
  });
  const viewers = query.data?.pages.flatMap((page) => page.viewers) ?? [];
  const total = query.data?.pages[0]?.viewerCount ?? 0n;
  // All signed-in viewers, as the server counts them: the list loads them a page at a time.
  const signedIn = query.data?.pages[0]?.signedInCount ?? 0n;
  if (!onAir) {
    const ended = stream.summary?.status === live.StreamStatus.ENDED;
    return (
      <p className="p-4 text-sm font-bold text-ink-soft">
        {t(ended ? "viewersList.endedTitle" : "viewersList.notYetTitle")}
      </p>
    );
  }
  if (query.isPending) return <div className="m-3 h-24 animate-pulse rounded-2xl bg-surface-2" />;
  return (
    <div className="min-h-0 flex-1 overflow-y-auto p-3" data-testid="viewers">
      <p className="px-1 pb-2 text-sm font-bold text-ink-soft" data-testid="viewers-total">
        {t("viewersList.total", {
          formatted: formatCount(i18n.language, total),
          signedIn: formatCount(i18n.language, signedIn),
        })}
      </p>
      {viewers.length === 0 ? (
        <div className="px-1 py-6 text-center">
          <p className="font-black">{t("viewersList.emptyTitle")}</p>
          <p className="mt-1 text-sm text-ink-soft">{t("viewersList.emptyBody")}</p>
        </div>
      ) : (
        <ul className="flex flex-col">
          {viewers.map(({ user, role }) => {
            if (!user) return null;
            const roleKey = CHAT_ROLE_KEYS[role];
            return (
              <li key={user.id} className="flex items-center gap-2 rounded-xl px-1 py-1.5">
                <span className="min-w-0 flex-1">
                  <span className="block truncate text-sm font-bold">{user.displayName}</span>
                  <span className="block truncate text-xs text-ink-soft">
                    @{user.handle}
                    {roleKey && ` · ${t(`chatRole.${roleKey}`)}`}
                  </span>
                </span>
                {role !== live.ChatRole.OWNER && (
                  <button
                    type="button"
                    aria-label={t("moderation.restrictUser", { name: user.displayName })}
                    title={t("moderation.restrictUser", { name: user.displayName })}
                    onClick={() => setRestricting(user)}
                    className="grid size-8 shrink-0 place-items-center rounded-full text-ink-soft hover:bg-surface-2 hover:text-danger"
                  >
                    <Timer className="size-4" />
                  </button>
                )}
              </li>
            );
          })}
        </ul>
      )}
      {query.hasNextPage && (
        <Button
          variant="ghost"
          size="sm"
          className="mx-auto mt-2 flex"
          loading={query.isFetchingNextPage}
          onClick={() => void query.fetchNextPage()}
        >
          {t("common:actions.more")}
        </Button>
      )}
      <RestrictDialog
        channelId={stream.summary?.channel?.id ?? ""}
        user={restricting}
        onClose={() => setRestricting(null)}
      />
    </div>
  );
}
