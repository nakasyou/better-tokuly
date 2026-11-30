import { useQuery } from "@tanstack/react-query";
import { errorReason, type live, toMillis } from "@tokuly/api";
import { liveKeys } from "@tokuly/core/live";
import { formatClock, formatCount } from "@tokuly/core/video";
import type { ReactNode } from "react";
import { useTranslation } from "react-i18next";
import { analyticsClient } from "#/lib/api";

/**
 * How an ended stream went: the headline numbers, viewers over time, and the
 * biggest supporters. Shown in the stream view in place of the encoder
 * settings once the stream is over.
 */
export function ReportPanel({ streamId }: { streamId: string }) {
  const { t, i18n } = useTranslation("live");
  const query = useQuery({
    queryKey: liveKeys.analytics(streamId),
    queryFn: async ({ signal }) => {
      try {
        return (await analyticsClient().getStreamAnalytics({ streamId }, { signal })).analytics;
      } catch (error) {
        // The numbers live in the analytics store; when it cannot answer, there is nothing to show yet.
        if (errorReason(error) === "ANALYTICS_UNAVAILABLE") return null;
        throw error;
      }
    },
  });
  const analytics = query.data;
  const report = analytics?.report;
  const count = (value: bigint | number) => formatCount(i18n.language, value);
  return (
    <section className="flex flex-col gap-4 rounded-card bg-surface p-4" data-testid="report">
      <h2 className="font-black">{t("analytics.title")}</h2>
      {query.isPending ? (
        <div className="h-32 animate-pulse rounded-2xl bg-surface-2" />
      ) : !analytics || !report ? (
        <div>
          <p className="font-black">{t("analytics.unavailableTitle")}</p>
          <p className="mt-1 text-sm text-ink-soft">{t("analytics.unavailableBody")}</p>
        </div>
      ) : (
        <>
          <dl className="grid grid-cols-4 gap-2">
            <Figure label={t("analytics.duration")}>
              {formatClock(Number(report.durationSeconds))}
            </Figure>
            <Figure label={t("analytics.peak")} testId="report-peak">
              {count(report.peakViewers)}
            </Figure>
            <Figure label={t("analytics.average")}>{report.averageViewers.toFixed(1)}</Figure>
            <Figure label={t("analytics.unique")}>{count(analytics.uniqueViewers)}</Figure>
            <Figure label={t("analytics.watchTime")}>
              {t("analytics.minutes", { count: Math.round(Number(analytics.watchSeconds) / 60) })}
            </Figure>
            <Figure label={t("analytics.averageWatch")}>
              {formatClock(analytics.averageWatchSeconds)}
            </Figure>
            <Figure label={t("analytics.chat")} testId="report-chat">
              {count(report.chatMessageCount)}
            </Figure>
            <Figure label={t("analytics.chatters")}>{count(analytics.uniqueChatters)}</Figure>
            <Figure label={t("analytics.likes")}>{count(report.likeCount)}</Figure>
            <Figure label={t("analytics.subscribers")}>{count(report.newSubscribers)}</Figure>
            <Figure label={t("analytics.gifts")}>{count(report.giftCount)}</Figure>
            <Figure label={t("analytics.giftCoins")}>
              {count(report.giftCoins)}
              <span className="ml-1.5 text-xs font-bold text-ink-faint">
                {t("analytics.net", { coins: count(report.giftNetCoins) })}
              </span>
            </Figure>
          </dl>
          {analytics.viewerSamples.length > 1 && (
            <ViewerChart samples={analytics.viewerSamples} label={t("analytics.viewers")} />
          )}
          {analytics.topSupporters.length > 0 && (
            <div>
              <h3 className="mb-2 text-sm font-black text-ink-soft">{t("supporters.title")}</h3>
              <ol className="flex flex-col gap-1.5">
                {analytics.topSupporters.map((supporter, index) => (
                  <li
                    key={supporter.user?.id ?? index}
                    className="flex items-center gap-3 text-sm font-bold"
                  >
                    <span className="w-5 text-center font-black text-ink-faint">{index + 1}</span>
                    <span className="min-w-0 flex-1 truncate">
                      {supporter.user?.displayName ?? t("supporters.gone")}
                    </span>
                    <span className="tabular-nums">🪙 {count(supporter.coins)}</span>
                  </li>
                ))}
              </ol>
            </div>
          )}
        </>
      )}
    </section>
  );
}

function Figure({
  label,
  testId,
  children,
}: {
  label: string;
  testId?: string;
  children: ReactNode;
}) {
  return (
    <div className="rounded-2xl bg-surface-2 px-3 py-2" data-testid={testId}>
      <dt className="text-xs font-black text-ink-soft">{label}</dt>
      <dd className="mt-0.5 truncate text-lg font-black tabular-nums">{children}</dd>
    </div>
  );
}

/** Viewers over the stream as an area, with its peak and the times at its two ends written out. */
function ViewerChart({ samples, label }: { samples: live.ViewerSample[]; label: string }) {
  const { t, i18n } = useTranslation("live");
  const values = samples.map((sample) => Number(sample.viewers));
  const peak = Math.max(1, ...values);
  const width = 600;
  const height = 120;
  const step = width / (values.length - 1);
  const points = values
    .map(
      (value, index) =>
        `${(index * step).toFixed(1)},${(height - (value / peak) * (height - 8)).toFixed(1)}`,
    )
    .join(" ");
  const time = (sample: live.ViewerSample | undefined) =>
    sample?.at
      ? new Date(toMillis(sample.at)).toLocaleTimeString(i18n.language, {
          hour: "2-digit",
          minute: "2-digit",
        })
      : "";
  return (
    <figure data-testid="viewer-chart">
      <figcaption className="mb-1 flex justify-between text-xs font-bold text-ink-faint">
        <span>{label}</span>
        <span className="tabular-nums">
          {t("analytics.peakMark", { formatted: peak.toLocaleString(i18n.language) })}
        </span>
      </figcaption>
      <svg
        viewBox={`0 0 ${width} ${height}`}
        preserveAspectRatio="none"
        className="h-28 w-full rounded-xl bg-surface-2"
        role="img"
        aria-label={label}
      >
        <polygon points={`0,${height} ${points} ${width},${height}`} className="fill-brand-soft" />
        <polyline
          points={points}
          fill="none"
          className="stroke-brand"
          strokeWidth="2.5"
          vectorEffect="non-scaling-stroke"
        />
      </svg>
      <div className="mt-1 flex justify-between text-xs font-bold text-ink-faint tabular-nums">
        <span>{time(samples[0])}</span>
        <span>{time(samples.at(-1))}</span>
      </div>
    </figure>
  );
}
