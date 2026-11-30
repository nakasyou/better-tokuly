import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { live, toMillis } from "@tokuly/api";
import { durationClock } from "@tokuly/core/format";
import {
  checkPoll,
  liveQueries,
  POLL_RULES,
  type PollProblem,
  pollShares,
  storePoll,
} from "@tokuly/core/live";
import { formatCount } from "@tokuly/core/video";
import { BarChart3, Plus, X } from "lucide-react";
import { useState } from "react";
import { useTranslation } from "react-i18next";
import { toast } from "sonner";
import { Button, IconButton } from "#/components/button";
import { Dialog } from "#/components/dialog";
import { pollClient } from "#/lib/api";
import { cn } from "#/lib/cn";
import { errorMessage } from "#/lib/errors";
import { useSecondTicks } from "#/lib/ticks";
import { TextInput } from "../overlays/fields";

const { StreamStatus } = live;

const fail = (error: unknown) => toast.error(errorMessage(error));

/**
 * The stream's polls: the open one with its votes as they come in (the room
 * applies the pushes), a way to start the next while none is open, and the
 * results of the ones before. What viewers see in the stream and in the
 * poll widget of OBS follows from here.
 */
export function PollsPanel({ stream }: { stream: live.Stream }) {
  const { t } = useTranslation("live");
  const streamId = stream.summary?.id ?? "";
  const [creating, setCreating] = useState(false);
  const polls = useQuery({ ...liveQueries.polls(pollClient, streamId), enabled: streamId !== "" });
  const open = stream.activePoll && !stream.activePoll.endedAt ? stream.activePoll : undefined;
  const past = (polls.data ?? []).filter((poll) => poll.id !== open?.id);
  const writable = stream.summary?.status !== StreamStatus.ENDED;
  return (
    <section className="flex flex-col gap-3 rounded-card bg-surface p-4" data-testid="polls">
      <header className="flex items-center gap-2">
        <h2 className="flex-1 font-black">{t("poll.title")}</h2>
        {writable && !open && (
          <Button size="sm" icon={<Plus />} onClick={() => setCreating(true)}>
            {t("poll.create")}
          </Button>
        )}
      </header>
      {open && <PollResult poll={open} canEnd />}
      {!open && past.length === 0 && !polls.isPending && (
        <p className="text-sm text-ink-soft">{t("poll.emptyBody")}</p>
      )}
      {past.length > 0 && (
        <>
          <h3 className="mt-1 text-sm font-black text-ink-soft">{t("poll.past")}</h3>
          {past.slice(0, 5).map((poll) => (
            <PollResult key={poll.id} poll={poll} canEnd={false} />
          ))}
        </>
      )}
      <CreatePollDialog streamId={streamId} open={creating} onClose={() => setCreating(false)} />
    </section>
  );
}

/** A poll's question, each option's share as a bar, the votes, and the time left. */
function PollResult({ poll, canEnd }: { poll: live.Poll; canEnd: boolean }) {
  const { t, i18n } = useTranslation("live");
  const queryClient = useQueryClient();
  const closed = poll.endedAt !== undefined;
  const now = useSecondTicks(!closed);
  const left = poll.endsAt ? Math.max(0, Math.ceil((toMillis(poll.endsAt) - now) / 1000)) : 0;
  const shares = pollShares(poll);
  const leading = Math.max(...poll.options.map((option) => Number(option.voteCount)));
  const end = useMutation({
    mutationFn: () => pollClient().endPoll({ pollId: poll.id }),
    onSuccess: ({ poll: ended }) => storePoll(queryClient, ended),
    onError: fail,
  });
  return (
    <article
      className="rounded-2xl border-2 border-line p-3"
      data-testid="poll"
      data-closed={closed}
    >
      <div className="flex items-start gap-2">
        <BarChart3 className="mt-0.5 size-4 shrink-0 text-brand" />
        <h4 className="min-w-0 flex-1 text-sm leading-snug font-black">{poll.question}</h4>
        <span className="shrink-0 text-xs font-bold text-ink-soft tabular-nums">
          {closed ? t("poll.closed") : t("poll.left", { clock: durationClock(left) })}
        </span>
      </div>
      <ul className="mt-2 flex flex-col gap-1.5">
        {poll.options.map((option, index) => {
          const wins = closed && leading > 0 && Number(option.voteCount) === leading;
          return (
            <li
              // Options never change once a poll is open.
              key={index}
              className="relative flex h-9 items-center gap-2 overflow-hidden rounded-xl bg-surface-2 px-3 text-sm font-bold"
            >
              <span
                className={cn(
                  "absolute inset-y-0 left-0 transition-[width] duration-500 ease-out",
                  wins ? "bg-lime" : "bg-brand-soft",
                )}
                style={{ width: `${shares[index]}%` }}
                aria-hidden
              />
              <span className="relative min-w-0 flex-1 truncate">{option.text}</span>
              <span className="relative shrink-0 tabular-nums" data-testid="poll-share">
                {formatCount(i18n.language, option.voteCount)} · {shares[index]}%
              </span>
            </li>
          );
        })}
      </ul>
      <div className="mt-2 flex items-center justify-between gap-2">
        <span className="text-xs font-bold text-ink-faint" data-testid="poll-votes">
          {t("poll.votes", { formatted: formatCount(i18n.language, poll.totalVotes) })}
        </span>
        {canEnd && !closed && (
          <Button
            variant="secondary"
            size="sm"
            loading={end.isPending}
            onClick={() => end.mutate()}
          >
            {t("poll.end")}
          </Button>
        )}
      </div>
    </article>
  );
}

/** What the server takes: 15 s to 30 min; these are the usual ones. */
const DURATIONS = [30, 60, 120, 300, 600] as const;

/** Opens a poll: a question, two to five options, how long it runs. */
function CreatePollDialog({
  streamId,
  open,
  onClose,
}: {
  streamId: string;
  open: boolean;
  onClose(): void;
}) {
  const { t } = useTranslation("live");
  const queryClient = useQueryClient();
  const [question, setQuestion] = useState("");
  const [options, setOptions] = useState(["", ""]);
  const [duration, setDuration] = useState<number>(60);
  // The server's rules, checked as the streamer types (graphemes, repeated options).
  const check = checkPoll(question, options);
  const problem = (kind: PollProblem | undefined, max: number) =>
    kind === "tooLong" ? t("poll.tooLong", { max }) : kind ? t(`poll.${kind}`) : undefined;
  const create = useMutation({
    mutationFn: () =>
      pollClient().createPoll({
        streamId,
        question: check.question,
        options: check.options,
        durationSeconds: duration,
      }),
    onSuccess: ({ poll }) => {
      storePoll(queryClient, poll);
      toast.success(t("poll.created"));
      setQuestion("");
      setOptions(["", ""]);
      onClose();
    },
    onError: fail,
  });
  return (
    <Dialog
      open={open}
      onClose={onClose}
      title={t("poll.createTitle")}
      description={t("poll.createLead")}
      footer={
        <Button loading={create.isPending} disabled={!check.ready} onClick={() => create.mutate()}>
          {t("poll.start")}
        </Button>
      }
    >
      <div className="flex flex-col gap-3">
        <TextInput
          label={t("poll.question")}
          value={question}
          error={problem(check.questionProblem, POLL_RULES.maxQuestion)}
          onChange={(event) => setQuestion(event.target.value)}
        />
        {options.map((option, index) => (
          // Aligned to the top: a message under a field must not move the remove button.
          <div key={index} className="flex items-start gap-2">
            <div className="min-w-0 flex-1">
              <TextInput
                label={t("poll.option", { number: index + 1 })}
                value={option}
                error={problem(check.optionProblems[index], POLL_RULES.maxOption)}
                onChange={(event) =>
                  setOptions(
                    options.map((value, at) => (at === index ? event.target.value : value)),
                  )
                }
              />
            </div>
            {options.length > 2 && (
              <IconButton
                label={t("poll.removeOption", { number: index + 1 })}
                // The label's line and gap above the input, then centred on it.
                className="mt-8"
                onClick={() => setOptions(options.filter((_, at) => at !== index))}
              >
                <X />
              </IconButton>
            )}
          </div>
        ))}
        {options.length < POLL_RULES.maxOptions && (
          <Button
            variant="ghost"
            size="sm"
            className="self-start"
            icon={<Plus />}
            onClick={() => setOptions([...options, ""])}
          >
            {t("poll.addOption")}
          </Button>
        )}
        <fieldset className="flex flex-wrap gap-2">
          <legend className="mb-2 text-sm font-bold">{t("poll.duration")}</legend>
          {DURATIONS.map((seconds) => (
            <button
              key={seconds}
              type="button"
              aria-pressed={duration === seconds}
              onClick={() => setDuration(seconds)}
              className={cn(
                "h-9 rounded-full border-2 px-3.5 text-sm font-black",
                duration === seconds
                  ? "border-ink bg-sun text-[#17122b]"
                  : "border-line text-ink-soft hover:text-ink",
              )}
            >
              {seconds < 60
                ? t("poll.seconds", { count: seconds })
                : t("poll.minutes", { count: seconds / 60 })}
            </button>
          ))}
        </fieldset>
      </div>
    </Dialog>
  );
}
