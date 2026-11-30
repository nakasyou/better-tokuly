import { useStore } from "@tanstack/react-form";
import type { common } from "@tokuly/api";
import { EMPTY_FORM, REMINDER_MINUTES, timeProblem, type WhenKind } from "@tokuly/core/plans";
import {
  capacityRule,
  PLACE_ADDRESS_MAX,
  PLACE_NAME_MAX,
  PLAN_TITLE_MAX,
  placeAddressRule,
  placeNameRule,
  planDescriptionRule,
  planTitleRule,
} from "@tokuly/core/plans/rules";
import { ChevronDown, SmilePlus } from "lucide-react";
import { useState } from "react";
import { withForm } from "#/components/ui/form";
import { SelectField } from "#/components/ui/select";
import { SwitchRow } from "#/components/ui/switch";
import { EmojiPicker } from "#/features/engagement";
import { cn } from "#/lib/cn";
import { useTranslation } from "#/lib/use-translation";
import { planTimeZone } from "../dates";
import { FriendChips } from "../friend-picker";
import { CURRENCIES } from "../money";
import { ChoiceChips } from "../parts";

const QUICK_EMOJI = ["🎤", "🍜", "🎬", "🛍️", "⚽", "📚", "🎡", "☕", "🎮", "🎂"];

/** The fields the time's check reads: a change of any of them checks the time again. */
const TIME_FIELDS = ["when", "time", "hasEnd", "endDate", "endTime"] as const;

/** Which field a refusal of the server belongs under. */
export const PLAN_FIELD_OF_REASON = {
  TITLE_REQUIRED: "title",
  TITLE_TOO_LONG: "title",
  DESCRIPTION_TOO_LONG: "description",
  TIME_INVALID: "date",
  PLACE_INVALID: "placeName",
  CAPACITY_INVALID: "capacity",
} as const;

/**
 * The fields of a plan, for creating and for editing one, by the rules of
 * `@tokuly/core/plans` (shared with the app: `formProblem` reads the same).
 * `invitees` is shown only `withInvitees` (a new plan: people are added to
 * an existing one from its page).
 */
export const PlanFields = withForm({
  defaultValues: EMPTY_FORM,
  props: { withInvitees: false },
  render: function PlanFieldsRender({ form, withInvitees }) {
    const { t } = useTranslation("plans");
    const [more, setMore] = useState(false);
    const [when, hasEnd, date, placeName, remindMinutesBefore, currency] = useStore(
      form.store,
      (state) =>
        [
          state.values.when,
          state.values.hasEnd,
          state.values.date,
          state.values.placeName,
          state.values.remindMinutesBefore,
          state.values.currency,
        ] as const,
    );
    // A wrong capacity keeps the folded settings open: a field that is not mounted is not checked.
    const capacityWrong = useStore(
      form.store,
      (state) => (state.fieldMeta.capacity?.errors.length ?? 0) > 0,
    );
    const open = more || capacityWrong;
    const reminderOptions = REMINDER_MINUTES.includes(
      remindMinutesBefore as (typeof REMINDER_MINUTES)[number],
    )
      ? [...REMINDER_MINUTES]
      : [...REMINDER_MINUTES, remindMinutesBefore];

    return (
      <div className="flex flex-col gap-5">
        <form.AppField name="emoji">
          {(emojiField) => (
            <>
              <div className="flex items-end gap-3">
                <emojiField.Control>
                  {(emoji: string, change) => (
                    <EmojiPicker
                      side="bottom"
                      onPick={change}
                      trigger={
                        <button
                          type="button"
                          aria-label={t("plan.form.emoji")}
                          className="pressable sticker grid size-14 shrink-0 place-items-center rounded-2xl bg-brand-soft text-3xl"
                        >
                          {emoji || <SmilePlus className="size-6 text-ink-soft" />}
                        </button>
                      }
                    />
                  )}
                </emojiField.Control>
                <form.AppField name="title" validators={{ onChange: planTitleRule }}>
                  {(field) => (
                    <field.TextField
                      namespace="plans"
                      className="min-w-0 flex-1"
                      label={t("plan.form.title")}
                      placeholder={t("plan.form.titlePlaceholder")}
                      maxLength={PLAN_TITLE_MAX}
                    />
                  )}
                </form.AppField>
              </div>
              <emojiField.Control>
                {(emoji: string, change) => (
                  <div className="scrollbar-none -mx-1 -mt-2 flex gap-1.5 overflow-x-auto px-1 py-1">
                    {QUICK_EMOJI.map((quick) => (
                      <button
                        key={quick}
                        type="button"
                        aria-label={quick}
                        aria-pressed={emoji === quick}
                        onClick={() => change(emoji === quick ? "" : quick)}
                        className={cn(
                          "grid size-10 shrink-0 place-items-center rounded-xl border-2 text-xl",
                          emoji === quick
                            ? "border-ink bg-lime"
                            : "border-transparent bg-surface-2",
                        )}
                      >
                        {quick}
                      </button>
                    ))}
                  </div>
                )}
              </emojiField.Control>
            </>
          )}
        </form.AppField>

        <div className="flex flex-col gap-2">
          <p className="px-1 text-sm font-bold text-ink-soft">{t("plan.form.when")}</p>
          <form.AppField name="when">
            {(field) => (
              <ChoiceChips<WhenKind>
                label={t("plan.form.when")}
                value={when}
                onChange={field.handleChange}
                options={[
                  { value: "tbd", label: t("plan.form.whenTbd") },
                  { value: "date", label: t("plan.form.whenDate") },
                  { value: "time", label: t("plan.form.whenTime") },
                ]}
              />
            )}
          </form.AppField>
          {when === "tbd" ? (
            <p className="px-1 text-sm text-ink-soft">{t("plan.form.tbdHint")}</p>
          ) : (
            <div className="flex flex-col gap-3 rounded-card bg-surface-2 p-3">
              <div className="grid grid-cols-2 gap-3">
                <form.AppField
                  name="date"
                  validators={{
                    onChangeListenTo: [...TIME_FIELDS],
                    onChange: ({ fieldApi }) => {
                      const problem = timeProblem(fieldApi.form.state.values, planTimeZone());
                      return problem ? t(`plan.form.errors.${problem}`) : undefined;
                    },
                  }}
                >
                  {(field) => (
                    <field.TextField
                      live
                      type="date"
                      label={t("plan.form.date")}
                      className={when === "date" ? "col-span-2" : undefined}
                    />
                  )}
                </form.AppField>
                {when === "time" && (
                  <form.AppField name="time">
                    {(field) => <field.TextField type="time" label={t("plan.form.time")} />}
                  </form.AppField>
                )}
              </div>
              <form.AppField name="hasEnd">
                {(field) => (
                  <SwitchRow
                    label={t("plan.form.hasEnd")}
                    checked={hasEnd}
                    onChange={(next) => {
                      field.handleChange(next);
                      if (!form.getFieldValue("endDate")) form.setFieldValue("endDate", date);
                    }}
                  />
                )}
              </form.AppField>
              {hasEnd && (
                <div className="grid grid-cols-2 gap-3">
                  <form.AppField name="endDate">
                    {(field) => (
                      <field.TextField
                        type="date"
                        label={t("plan.form.endDate")}
                        min={date}
                        className={when === "date" ? "col-span-2" : undefined}
                      />
                    )}
                  </form.AppField>
                  {when === "time" && (
                    <form.AppField name="endTime">
                      {(field) => <field.TextField type="time" label={t("plan.form.endTime")} />}
                    </form.AppField>
                  )}
                </div>
              )}
            </div>
          )}
        </div>

        <div className="flex flex-col gap-3">
          <form.AppField name="placeName" validators={{ onChange: placeNameRule }}>
            {(field) => (
              <field.TextField
                live
                namespace="plans"
                label={t("plan.form.place")}
                placeholder={t("plan.form.placePlaceholder")}
                maxLength={PLACE_NAME_MAX}
              />
            )}
          </form.AppField>
          {placeName.trim() && (
            <form.AppField name="address" validators={{ onChange: placeAddressRule }}>
              {(field) => (
                <field.TextField
                  live
                  namespace="plans"
                  aria-label={t("plan.form.address")}
                  placeholder={t("plan.form.addressPlaceholder")}
                  maxLength={PLACE_ADDRESS_MAX}
                />
              )}
            </form.AppField>
          )}
        </div>

        {withInvitees && (
          <form.AppField name="invitees">
            {(field) => (
              <field.Control>
                {(invitees: common.UserSummary[], change) => (
                  <FriendChips
                    label={t("plan.form.invitees")}
                    users={invitees}
                    onChange={change}
                    addLabel={t("plan.form.addInvitees")}
                    pickerTitle={t("plan.form.inviteesTitle")}
                  />
                )}
              </field.Control>
            )}
          </form.AppField>
        )}

        <form.AppField name="description" validators={{ onChange: planDescriptionRule }}>
          {(field) => (
            <field.TextArea
              live
              namespace="plans"
              label={t("plan.form.description")}
              placeholder={t("plan.form.descriptionPlaceholder")}
            />
          )}
        </form.AppField>

        <div>
          <button
            type="button"
            aria-expanded={open}
            onClick={() => setMore(!open)}
            className="flex items-center gap-1 px-1 text-sm font-bold text-ink-soft hover:text-ink"
          >
            {t("plan.form.more")}
            <ChevronDown className={cn("size-4 transition-transform", open && "rotate-180")} />
          </button>
          {/* Folded, not unmounted: the capacity is still checked when the form is sent. */}
          <div
            className={cn(
              "mt-2 flex-col gap-2 rounded-card bg-surface-2 p-3",
              open ? "flex" : "hidden",
            )}
          >
            <form.AppField name="remindDayBefore">
              {(field) => (
                <field.Control>
                  {(checked: boolean, change) => (
                    <SwitchRow
                      label={t("plan.form.remindDayBefore")}
                      checked={checked}
                      onChange={change}
                    />
                  )}
                </field.Control>
              )}
            </form.AppField>
            <form.AppField name="remindMinutesBefore">
              {(field) => (
                <SelectField
                  label={t("plan.form.remindBefore")}
                  value={String(remindMinutesBefore)}
                  onChange={(minutes) => field.handleChange(Number(minutes))}
                  options={reminderOptions.map((minutes) => ({
                    value: String(minutes),
                    label:
                      minutes === 0
                        ? t("plan.form.remindOff")
                        : t("plan.form.remindMinutes", { count: minutes }),
                  }))}
                />
              )}
            </form.AppField>
            <form.AppField name="guestsCanInvite">
              {(field) => (
                <field.Control>
                  {(checked: boolean, change) => (
                    <SwitchRow
                      label={t("plan.form.guestsCanInvite")}
                      hint={t("plan.form.guestsCanInviteHint")}
                      checked={checked}
                      onChange={change}
                    />
                  )}
                </field.Control>
              )}
            </form.AppField>
            <form.AppField name="capacity" validators={{ onChange: capacityRule }}>
              {(field) => (
                <field.TextField
                  live
                  namespace="plans"
                  type="number"
                  inputMode="numeric"
                  min={1}
                  label={t("plan.form.capacity")}
                  hint={t("plan.form.capacityHint")}
                  placeholder={t("plan.form.capacityPlaceholder")}
                />
              )}
            </form.AppField>
            <form.AppField name="currency">
              {(field) => (
                <SelectField
                  label={t("plan.form.currency")}
                  value={currency}
                  onChange={field.handleChange}
                  options={[...new Set([...CURRENCIES, currency])].map((code) => ({
                    value: code,
                    label: code,
                  }))}
                />
              )}
            </form.AppField>
          </div>
        </div>
      </div>
    );
  },
});
