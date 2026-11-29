import { useStore } from "@tanstack/react-form";
import { useQueryClient } from "@tanstack/react-query";
import { useNavigate } from "@tanstack/react-router";
import { type common, fromDate } from "@tokuly/api";
import {
  POLL_TITLE_MAX,
  pollDeadlineRule,
  pollDescriptionRule,
  pollSlotsRule,
  pollTitleRule,
} from "@tokuly/core/plans/rules";
import { Plus, X } from "lucide-react";
import { toast } from "sonner";
import { Button } from "#/components/ui/button";
import { reasonOf, useAppForm } from "#/components/ui/form";
import { Page } from "#/components/ui/page";
import { SwitchRow } from "#/components/ui/switch";
import { errorMessage } from "#/lib/errors";
import { useTranslation } from "#/lib/use-translation";
import { pollClient, rememberPoll } from "../api";
import { formatDay, fromDateTimeInput, planTimeZone } from "../dates";
import { FriendChips } from "../friend-picker";
import { ChoiceChips } from "../parts";
import { DatePicker } from "./date-picker";
import { buildSlots, type TimeRange } from "./model";

/** The candidates a poll form makes: the days, as whole days or at each of the times. */
const slotsOf = (days: string[], timed: boolean, times: TimeRange[]) =>
  buildSlots(days, timed ? times : null);

/** The deadline field as a moment (ms, on the account's clock), or none while it is empty. */
const deadlineOf = (deadline: string) =>
  deadline ? (fromDateTimeInput(deadline)?.getTime() ?? Number.NaN) : undefined;

/** `/plans/polls/new`: a date poll — candidate days from a calendar, optionally with times. */
export function PollNewScreen() {
  const { t, i18n } = useTranslation("plans");
  const navigate = useNavigate();
  const queryClient = useQueryClient();

  const form = useAppForm({
    defaultValues: {
      title: "",
      description: "",
      days: [] as string[],
      timed: false,
      times: [{ start: "18:00", end: "" }] as TimeRange[],
      invitees: [] as common.UserSummary[],
      openToFriends: true,
      deadline: "",
    },
    onSubmit: async ({ value }) => {
      const deadline = deadlineOf(value.deadline);
      try {
        const { poll } = await pollClient().createPoll({
          title: value.title.trim(),
          description: value.description.trim(),
          slots: slotsOf(value.days, value.timed, value.times),
          inviteeIds: value.invitees.map((user) => user.id),
          openToFriends: value.openToFriends,
          deadline: deadline !== undefined ? fromDate(new Date(deadline)) : undefined,
          timeZone: planTimeZone(),
        });
        rememberPoll(queryClient, poll);
        toast.success(t("poll.created"));
        if (poll)
          void navigate({
            to: "/plans/polls/$pollId",
            params: { pollId: poll.shortId || poll.id },
            replace: true,
          });
      } catch (error) {
        toast.error(errorMessage(error, { namespace: "plans" }));
      }
    },
  });
  const [days, timed, times] = useStore(form.store, (state) => [
    state.values.days,
    state.values.timed,
    state.values.times,
  ]);
  const slots = slotsOf(days, timed, times);

  return (
    <Page title={t("poll.newTitle")} back="/plans">
      <form.AppForm>
        <form.Form className="flex flex-col gap-6">
          <form.AppField name="title" validators={{ onChange: pollTitleRule }}>
            {(field) => (
              <field.TextField
                namespace="plans"
                label={t("poll.form.title")}
                placeholder={t("poll.form.titlePlaceholder")}
                maxLength={POLL_TITLE_MAX}
              />
            )}
          </form.AppField>

          <form.AppField
            name="days"
            validators={{
              onChangeListenTo: ["timed", "times"],
              onChange: ({ value, fieldApi }) =>
                reasonOf(
                  pollSlotsRule,
                  slotsOf(
                    value,
                    fieldApi.form.getFieldValue("timed"),
                    fieldApi.form.getFieldValue("times"),
                  ),
                ),
            }}
          >
            {(field) => (
              <div className="flex flex-col gap-2">
                <p className="px-1 text-sm font-bold text-ink-soft">{t("poll.form.days")}</p>
                <div className="sticker rounded-card bg-surface p-3">
                  <DatePicker value={days} onChange={field.handleChange} />
                </div>
                {days.length > 0 ? (
                  <ul className="flex flex-wrap gap-1.5" aria-label={t("poll.form.chosen")}>
                    {days.map((day) => (
                      <li
                        key={day}
                        className="inline-flex h-8 items-center gap-1 rounded-full bg-lime pr-1 pl-3 text-sm font-black text-[#17122b]"
                      >
                        {formatDay(day, i18n.language)}
                        <button
                          type="button"
                          aria-label={t("poll.form.removeDay", {
                            day: formatDay(day, i18n.language),
                          })}
                          onClick={() => field.handleChange(days.filter((other) => other !== day))}
                          className="grid size-6 place-items-center rounded-full hover:bg-black/10"
                        >
                          <X className="size-3.5" />
                        </button>
                      </li>
                    ))}
                  </ul>
                ) : (
                  <p className="px-1 text-sm text-ink-soft">{t("poll.form.daysHint")}</p>
                )}
              </div>
            )}
          </form.AppField>

          <div className="flex flex-col gap-2">
            <p className="px-1 text-sm font-bold text-ink-soft">{t("poll.form.timeMode")}</p>
            <form.AppField name="timed">
              {(field) => (
                <ChoiceChips
                  label={t("poll.form.timeMode")}
                  value={timed ? "timed" : "day"}
                  onChange={(mode) => field.handleChange(mode === "timed")}
                  options={[
                    { value: "day", label: t("poll.form.dayOnly") },
                    { value: "timed", label: t("poll.form.withTime") },
                  ]}
                />
              )}
            </form.AppField>
            {timed && (
              <form.AppField name="times" mode="array">
                {(list) => (
                  <div className="flex flex-col gap-2 rounded-card bg-surface-2 p-3">
                    {times.map((_, index) => (
                      <div key={index} className="flex items-end gap-2">
                        <form.AppField name={`times[${index}].start`}>
                          {(field) => (
                            <field.TextField
                              type="time"
                              className="min-w-0 flex-1"
                              label={index === 0 ? t("poll.form.from") : undefined}
                              aria-label={t("poll.form.from")}
                            />
                          )}
                        </form.AppField>
                        <form.AppField name={`times[${index}].end`}>
                          {(field) => (
                            <field.TextField
                              type="time"
                              className="min-w-0 flex-1"
                              label={index === 0 ? t("poll.form.until") : undefined}
                              aria-label={t("poll.form.until")}
                            />
                          )}
                        </form.AppField>
                        <Button
                          variant="ghost"
                          size="icon"
                          className="size-12 shrink-0"
                          aria-label={t("poll.form.removeTime")}
                          disabled={times.length === 1}
                          onClick={() => list.removeValue(index)}
                        >
                          <X className="size-5" />
                        </Button>
                      </div>
                    ))}
                    <Button
                      variant="ghost"
                      size="sm"
                      className="self-start"
                      icon={<Plus className="size-4" />}
                      onClick={() => list.pushValue({ start: "", end: "" })}
                    >
                      {t("poll.form.addTime")}
                    </Button>
                    <p className="px-1 text-xs text-ink-faint">{t("poll.form.timesHint")}</p>
                  </div>
                )}
              </form.AppField>
            )}
            <p className="px-1 text-sm font-bold" aria-live="polite">
              {t("poll.form.slotCount", { count: slots.length })}
            </p>
            <form.AppField name="days">
              {(field) => <field.Errors namespace="plans" />}
            </form.AppField>
          </div>

          <form.AppField name="invitees">
            {(field) => (
              <field.Control>
                {(invitees: common.UserSummary[], change) => (
                  <FriendChips
                    label={t("poll.form.invitees")}
                    users={invitees}
                    onChange={change}
                    addLabel={t("poll.form.addInvitees")}
                    pickerTitle={t("poll.form.inviteesTitle")}
                  />
                )}
              </field.Control>
            )}
          </form.AppField>
          <div className="rounded-card bg-surface p-1.5">
            <form.AppField name="openToFriends">
              {(field) => (
                <field.Control>
                  {(checked: boolean, change) => (
                    <SwitchRow
                      label={t("poll.form.openToFriends")}
                      hint={t("poll.form.openToFriendsHint")}
                      checked={checked}
                      onChange={change}
                    />
                  )}
                </field.Control>
              )}
            </form.AppField>
          </div>
          <form.AppField
            name="deadline"
            validators={{
              onChange: ({ value }) => reasonOf(pollDeadlineRule(Date.now()), deadlineOf(value)),
            }}
          >
            {(field) => (
              <field.TextField
                namespace="plans"
                type="datetime-local"
                label={t("poll.form.deadline")}
                hint={t("poll.form.deadlineHint")}
              />
            )}
          </form.AppField>
          <form.AppField name="description" validators={{ onChange: pollDescriptionRule }}>
            {(field) => (
              <field.TextArea
                live
                namespace="plans"
                label={t("poll.form.description")}
                placeholder={t("poll.form.descriptionPlaceholder")}
              />
            )}
          </form.AppField>

          <form.SubmitButton size="lg" block>
            {t("poll.create")}
          </form.SubmitButton>
        </form.Form>
      </form.AppForm>
    </Page>
  );
}
