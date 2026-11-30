import { useInfiniteQuery } from "@tanstack/react-query";
import { type live, toMillis } from "@tokuly/api";
import { liveKeys } from "@tokuly/core/live";
import { formatCount } from "@tokuly/core/video";
import { useTranslation } from "react-i18next";
import { Button } from "#/components/button";
import { giftClient } from "#/lib/api";

/**
 * The gifts this stream received, newest first, with the total and what
 * reaches the streamer after the fee. The room reads it again with every
 * pushed gift (`useStudioRoom`).
 */
export function GiftsPane({ stream }: { stream: live.Stream }) {
  const { t, i18n } = useTranslation("live");
  const streamId = stream.summary?.id ?? "";
  const channelId = stream.summary?.channel?.id ?? "";
  const query = useInfiniteQuery({
    queryKey: liveKeys.receivedGifts(channelId, streamId),
    queryFn: ({ pageParam, signal }) =>
      giftClient().listReceivedGifts(
        { channelId, streamId, page: { cursor: pageParam, limit: 30 } },
        { signal },
      ),
    initialPageParam: "",
    getNextPageParam: (last) => last.page?.nextCursor || undefined,
    enabled: channelId !== "",
  });
  const gifts = query.data?.pages.flatMap((page) => page.gifts) ?? [];
  const first = query.data?.pages[0];
  const count = (value: bigint) => formatCount(i18n.language, value);
  const time = (gift: live.Gift) =>
    gift.createdAt
      ? new Date(toMillis(gift.createdAt)).toLocaleTimeString(i18n.language, {
          hour: "2-digit",
          minute: "2-digit",
        })
      : "";
  if (query.isPending) return <div className="m-3 h-24 animate-pulse rounded-2xl bg-surface-2" />;
  return (
    <div className="min-h-0 flex-1 overflow-y-auto p-3" data-testid="gifts">
      {first && first.totalCoins > 0n && (
        <p
          className="mb-3 flex flex-wrap items-baseline gap-x-3 rounded-2xl bg-surface-2 px-3 py-2"
          data-testid="gifts-total"
        >
          <span className="text-sm font-bold text-ink-soft">{t("giftHistory.total")}</span>
          <span className="text-lg font-black tabular-nums">🪙 {count(first.totalCoins)}</span>
          <span className="text-xs font-bold text-ink-soft">
            {t("giftHistory.totalNet", { coins: count(first.totalNetCoins) })}
          </span>
        </p>
      )}
      {gifts.length === 0 ? (
        <div className="px-1 py-6 text-center">
          <p className="font-black">{t("giftHistory.emptyReceivedTitle")}</p>
          <p className="mt-1 text-sm text-ink-soft">{t("giftHistory.emptyReceivedBody")}</p>
        </div>
      ) : (
        <ul className="flex flex-col gap-1.5">
          {gifts.map((gift) => (
            <li
              key={gift.id}
              className="rounded-2xl bg-sun/30 px-3 py-2 text-sm"
              data-testid="gift-row"
            >
              <span className="flex items-baseline gap-2">
                <span className="min-w-0 flex-1 truncate font-black">
                  {gift.sender?.displayName ?? t("giftHistory.senderGone")}
                </span>
                <span className="shrink-0 font-black tabular-nums">🪙 {count(gift.coins)}</span>
              </span>
              {gift.message && <span className="mt-0.5 block break-words">{gift.message}</span>}
              <span className="mt-0.5 block text-xs font-bold text-ink-faint tabular-nums">
                {time(gift)} · {t("giftHistory.net", { coins: count(gift.netCoins) })}
              </span>
            </li>
          ))}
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
    </div>
  );
}
