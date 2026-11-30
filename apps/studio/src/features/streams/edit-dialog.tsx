import { timestampFromMs } from "@bufbuild/protobuf/wkt";
import { useMutation, useQueryClient } from "@tanstack/react-query";
import { type common, live, toMillis } from "@tokuly/api";
import { storeStream } from "@tokuly/core/live";
import { useState } from "react";
import { useTranslation } from "react-i18next";
import { toast } from "sonner";
import { Button } from "#/components/button";
import { Dialog } from "#/components/dialog";
import { streamClient } from "#/lib/api";
import { errorMessage } from "#/lib/errors";
import { AUDIENCES, CONTROL, localInput, offeredAudience } from "./fields";

const { StreamStatus } = live;

/**
 * Changes what viewers read about a stream: its title, description and
 * audience, and while it has not started, when it starts. What the server
 * keeps fixed is not offered: the schedule once on air, everything but the
 * words and the audience once over. The rest (tags, thumbnail, delivery) is
 * on the web's form.
 */
export function EditStreamDialog({
  stream,
  open,
  onClose,
}: {
  stream: live.Stream;
  open: boolean;
  onClose(): void;
}) {
  const { t } = useTranslation("studio");
  return (
    <Dialog open={open} onClose={onClose} title={t("live:form.editTitle")}>
      {/* The dialog mounts it per opening: the form starts from the stream as it is now. */}
      <EditForm stream={stream} onDone={onClose} />
    </Dialog>
  );
}

function EditForm({ stream, onDone }: { stream: live.Stream; onDone(): void }) {
  const { t } = useTranslation("studio");
  const queryClient = useQueryClient();
  const summary = stream.summary;
  const upcoming = summary?.status === StreamStatus.UPCOMING;
  const scheduledMs = summary?.scheduledAt ? toMillis(summary.scheduledAt) : undefined;
  const [title, setTitle] = useState(summary?.title ?? "");
  const [description, setDescription] = useState(stream.description);
  const [visibility, setVisibility] = useState<common.Visibility>(
    summary?.visibility ?? AUDIENCES[0].value,
  );
  const [scheduled, setScheduled] = useState(scheduledMs !== undefined);
  const [when, setWhen] = useState(() => localInput(scheduledMs ?? Date.now() + 60 * 60_000));
  const audienceHere = offeredAudience(summary?.visibility ?? AUDIENCES[0].value);
  // The start as it is, to the minute the field shows: sent again, it would lose its seconds,
  // and a start already past (a streamer running late) would be refused with the whole edit.
  const startMoved = scheduledMs === undefined || when !== localInput(scheduledMs);

  const save = useMutation({
    mutationFn: async () =>
      (
        await streamClient().updateStream({
          streamId: summary?.id ?? "",
          title: title.trim(),
          description: description.trim(),
          // An audience set on the web (a circle, close friends) stays as it is.
          visibility: audienceHere ? visibility : undefined,
          // The schedule can change only before the stream is on air, and is sent only when moved.
          scheduledAt:
            upcoming && scheduled && startMoved
              ? timestampFromMs(new Date(when).getTime())
              : undefined,
          clearSchedule: upcoming && !scheduled && scheduledMs !== undefined,
        })
      ).stream,
    onSuccess: (saved) => {
      storeStream(queryClient, saved);
      toast.success(t("live:form.saved"));
      onDone();
    },
    onError: (error) => toast.error(errorMessage(error)),
  });

  return (
    <form
      className="flex flex-col gap-4"
      onSubmit={(event) => {
        event.preventDefault();
        if (title.trim()) save.mutate();
      }}
      data-testid="edit-stream"
    >
      <label className="flex flex-col gap-1.5 text-sm font-bold">
        {t("live:form.title")}
        <input
          className={CONTROL}
          value={title}
          maxLength={100}
          onChange={(event) => setTitle(event.target.value)}
        />
      </label>
      <label className="flex flex-col gap-1.5 text-sm font-bold">
        {t("live:form.description")}
        <textarea
          className="min-h-28 rounded-control border-2 border-line bg-surface px-3 py-2 font-medium focus:border-brand"
          value={description}
          maxLength={5000}
          onChange={(event) => setDescription(event.target.value)}
        />
      </label>
      {audienceHere ? (
        <label className="flex flex-col gap-1.5 text-sm font-bold">
          {t("live:form.visibility")}
          <select
            className={CONTROL}
            value={visibility}
            onChange={(event) => setVisibility(Number(event.target.value) as common.Visibility)}
          >
            {AUDIENCES.map((audience) => (
              <option key={audience.key} value={audience.value}>
                {t(`live:visibility.${audience.key}`)}
              </option>
            ))}
          </select>
        </label>
      ) : (
        <p className="text-sm text-ink-soft">{t("edit.audienceOnWeb")}</p>
      )}
      {upcoming && (
        <>
          <label className="flex items-center gap-2 text-sm font-bold">
            <input
              type="checkbox"
              className="size-4 accent-[var(--brand)]"
              checked={scheduled}
              onChange={(event) => setScheduled(event.target.checked)}
            />
            {t("create.schedule")}
          </label>
          {scheduled && (
            <label className="flex flex-col gap-1.5 text-sm font-bold">
              {t("create.when")}
              <input
                type="datetime-local"
                className={CONTROL}
                value={when}
                onChange={(event) => setWhen(event.target.value)}
              />
            </label>
          )}
        </>
      )}
      <footer className="flex justify-end">
        <Button type="submit" disabled={title.trim() === ""} loading={save.isPending}>
          {t("live:form.save")}
        </Button>
      </footer>
    </form>
  );
}
