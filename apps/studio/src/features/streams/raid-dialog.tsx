import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import type { live } from "@tokuly/api";
import { liveKeys, liveQueries, raidTargetGone, storeStream } from "@tokuly/core/live";
import { formatCount } from "@tokuly/core/video";
import { Swords } from "lucide-react";
import { useState } from "react";
import { useTranslation } from "react-i18next";
import { toast } from "sonner";
import { Button } from "#/components/button";
import { Dialog } from "#/components/dialog";
import { streamClient } from "#/lib/api";
import { cn } from "#/lib/cn";
import { errorMessage } from "#/lib/errors";

/**
 * Ends the stream by sending its viewers to another one on air: the streamer
 * picks it (friends' streams first), and the server moves the audience
 * along and ends this stream.
 */
export function RaidDialog({
  streamId,
  open,
  onClose,
}: {
  streamId: string;
  open: boolean;
  onClose(): void;
}) {
  const { t } = useTranslation("live");
  return (
    <Dialog open={open} onClose={onClose} title={t("raid.title")} description={t("raid.lead")}>
      {/* The dialog mounts it per opening: the list is read afresh and nothing is picked. */}
      <RaidPicker streamId={streamId} onDone={onClose} />
    </Dialog>
  );
}

function RaidPicker({ streamId, onDone }: { streamId: string; onDone(): void }) {
  const { t, i18n } = useTranslation("live");
  const queryClient = useQueryClient();
  const [target, setTarget] = useState<live.StreamSummary | null>(null);
  const candidates = useQuery({ ...liveQueries.raidTargets(streamClient, streamId), staleTime: 0 });
  const raid = useMutation({
    mutationFn: () => streamClient().raidStream({ streamId, targetStreamId: target?.id ?? "" }),
    onSuccess: (response) => {
      storeStream(queryClient, response.stream);
      toast.success(
        t("raid.done", {
          name: response.target?.channel?.name ?? "",
          formatted: formatCount(i18n.language, response.viewerCount),
        }),
      );
      onDone();
    },
    onError: (error) => {
      toast.error(errorMessage(error));
      // It went off air since the list was read: not offered again.
      if (raidTargetGone(error)) {
        setTarget(null);
        void queryClient.invalidateQueries({ queryKey: liveKeys.raidTargets(streamId) });
      }
    },
  });
  const list = candidates.data ?? [];
  return (
    <>
      {candidates.isPending ? (
        <div className="h-24 animate-pulse rounded-2xl bg-surface-2" />
      ) : list.length > 0 ? (
        <ul
          className="flex max-h-80 flex-col gap-2 overflow-y-auto"
          aria-label={t("raid.title")}
          data-testid="raid-targets"
        >
          {list.map((candidate) => (
            <li key={candidate.id}>
              <button
                type="button"
                aria-pressed={target?.id === candidate.id}
                onClick={() => setTarget(candidate)}
                className={cn(
                  "block w-full rounded-2xl border-2 px-3 py-2 text-left",
                  target?.id === candidate.id ? "border-ink bg-brand-soft" : "border-line",
                )}
              >
                <span className="line-clamp-2 text-sm leading-snug font-black">
                  {candidate.title}
                </span>
                <span className="mt-0.5 flex gap-2 text-xs font-bold text-ink-soft">
                  <span className="min-w-0 truncate">{candidate.channel?.name}</span>
                  <span className="shrink-0 text-ink-faint">
                    {t("viewers", { formatted: formatCount(i18n.language, candidate.viewerCount) })}
                  </span>
                </span>
              </button>
            </li>
          ))}
        </ul>
      ) : (
        <div className="py-4 text-center">
          <p className="font-black">{t("raid.emptyTitle")}</p>
          <p className="mt-1 text-sm text-ink-soft">{t("raid.emptyBody")}</p>
        </div>
      )}
      <footer className="flex justify-end">
        <Button
          variant="danger"
          icon={<Swords />}
          disabled={!target}
          loading={raid.isPending}
          onClick={() => raid.mutate()}
        >
          {t("raid.confirm")}
        </Button>
      </footer>
    </>
  );
}
