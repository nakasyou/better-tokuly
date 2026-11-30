import { live, toMillis } from "@tokuly/api";
import { formatClock, formatCount } from "@tokuly/core/video";
import { Clock, Eye, Gift, Heart, TrendingUp } from "lucide-react";
import type { ReactNode } from "react";
import { useTranslation } from "react-i18next";
import { useSecondTicks } from "#/lib/ticks";
import { useRealtimeStats } from "../chat/room";

const { StreamStatus } = live;

/**
 * The numbers a streamer glances at: viewers, peak and likes as the stream's
 * topic pushes them (`stats`), the gift total read again with each pushed
 * gift, and how long it has been on air.
 */
export function StatsBar({ stream }: { stream: live.Stream }) {
  const { t, i18n } = useTranslation("studio");
  const summary = stream.summary;
  const onAir = summary?.status === StreamStatus.LIVE;
  const stats = useRealtimeStats(summary?.id ?? "", onAir).data;
  const now = useSecondTicks(onAir);
  if (!summary) return null;
  const count = (value: bigint) => formatCount(i18n.language, value);
  const startedAt = summary.startedAt ? toMillis(summary.startedAt) : 0;
  return (
    <dl className="grid grid-cols-5 gap-2" aria-label={t("stats.label")} data-testid="stats-bar">
      <Stat icon={<Eye />} label={t("stats.viewers")} testId="stat-viewers">
        {onAir ? count(summary.viewerCount) : "–"}
      </Stat>
      <Stat icon={<TrendingUp />} label={t("stats.peak")}>
        {count(summary.peakViewerCount)}
      </Stat>
      <Stat icon={<Heart />} label={t("stats.likes")}>
        {count(summary.likeCount)}
      </Stat>
      <Stat icon={<Gift />} label={t("stats.gifts")} testId="stat-gifts">
        {stats ? t("stats.giftCoins", { formatted: count(stats.giftCoins) }) : "–"}
      </Stat>
      <Stat icon={<Clock />} label={t("stats.uptime")}>
        {onAir && startedAt ? formatClock((now - startedAt) / 1000) : "–"}
      </Stat>
    </dl>
  );
}

function Stat({
  icon,
  label,
  testId,
  children,
}: {
  icon: ReactNode;
  label: string;
  testId?: string;
  children: ReactNode;
}) {
  return (
    <div className="rounded-2xl bg-surface px-3 py-2 [&_svg]:size-3.5" data-testid={testId}>
      <dt className="flex items-center gap-1 text-xs font-black text-ink-soft">
        {icon}
        {label}
      </dt>
      <dd className="mt-0.5 truncate text-lg font-black tabular-nums">{children}</dd>
    </div>
  );
}
