import { useStore } from "@tanstack/react-form";
import { useQueryClient } from "@tanstack/react-query";
import { useNavigate } from "@tanstack/react-router";
import { type common, fromDate, spaces, toMillis } from "@tokuly/api";
import { answerSpace, parseTags, rememberSpace, spacesKeys } from "@tokuly/core/spaces";
import {
  SPACE_TAGS_MAX,
  SPACE_TITLE_MAX,
  spaceStartRule,
  spaceTagsRule,
  spaceTitleRule,
} from "@tokuly/core/spaces/rules";
import { Plus, X } from "lucide-react";
import { useState } from "react";
import { toast } from "sonner";
import { Avatar } from "#/components/ui/avatar";
import { Dialog } from "#/components/ui/dialog";
import { reasonOf, useAppForm } from "#/components/ui/form";
import { SelectField } from "#/components/ui/select";
import { Tabs } from "#/components/ui/tabs";
import { accountTimeZone, zonedMoment } from "#/lib/account-time";
import { cn } from "#/lib/cn";
import { errorMessage } from "#/lib/errors";
import { useTranslation } from "#/lib/use-translation";
import { spaceClient, useSpacesConfig } from "./api";
import { FriendPicker } from "./friend-picker";
import { AudienceLabel, PersonName } from "./parts";
import { adoptSpace, ensureAudioFocus } from "./session";
import { inputsOf, minuteOf, suggestedStart } from "./when";

const AUDIENCES = [
  spaces.SpaceAudience.FRIENDS,
  spaces.SpaceAudience.PUBLIC,
  spaces.SpaceAudience.INVITED,
] as const;

type Language = "none" | "ja" | "en";

export interface SpaceFormProps {
  open: boolean;
  onOpenChange(open: boolean): void;
  /** The room being changed; without it the form creates one. */
  space?: spaces.Space;
  /** Opens on "schedule" rather than "start now" (creating only). */
  schedule?: boolean;
}

/**
 * Opens a room on the spot, plans one, or changes one: title, tags, who may
 * come, the language, the time and friends to invite right away.
 */
export function SpaceForm({ open, onOpenChange, space, schedule }: SpaceFormProps) {
  // The fields start from the room each time the sheet opens.
  return (
    <Dialog
      open={open}
      onOpenChange={onOpenChange}
      title={<FormTitle space={space} />}
      className="sm:w-[min(34rem,calc(100vw-2rem))]"
    >
      {open && <Fields space={space} schedule={schedule} onDone={() => onOpenChange(false)} />}
    </Dialog>
  );
}

function FormTitle({ space }: { space?: spaces.Space }) {
  const { t } = useTranslation("spaces");
  return space ? t("form.editTitle") : t("form.createTitle");
}

function Fields({
  space,
  schedule,
  onDone,
}: {
  space?: spaces.Space;
  schedule?: boolean;
  onDone(): void;
}) {
  const { t } = useTranslation("spaces");
  const queryClient = useQueryClient();
  const navigate = useNavigate();
  const config = useSpacesConfig().data;
  const zone = accountTimeZone();
  const upcoming = space?.state === spaces.SpaceState.SCHEDULED;
  const planned = toMillis(space?.scheduledAt);

  const audioOff = config?.audioEnabled === false;
  const maxTags = config?.maxTags || SPACE_TAGS_MAX;
  const maxDays = config?.maxScheduleDays || 30;
  const initialStart = planned ? inputsOf(planned, zone) : suggestedStart(Date.now(), zone);
  /** When the room starts by the date and time fields (ms), or none while they say no moment. */
  const momentOf = (date: string, clock: string) => {
    const minute = minuteOf(clock);
    return date && minute !== null ? zonedMoment(date, minute, zone) : undefined;
  };
  const [picking, setPicking] = useState(false);

  const form = useAppForm({
    defaultValues: {
      title: space?.title ?? "",
      tags: space ? space.tags.map((tag) => `#${tag}`).join(" ") : "",
      audience: space?.audience ?? spaces.SpaceAudience.FRIENDS,
      language: (space?.language === "ja" || space?.language === "en"
        ? space.language
        : "none") as Language,
      mode: (schedule || upcoming ? "later" : "now") as "now" | "later",
      date: initialStart.date,
      clock: initialStart.clock,
      invitees: [] as common.UserSummary[],
    },
    onSubmit: async ({ value }) => {
      try {
        const response = await save(value);
        const saved = response?.space;
        if (!saved) return;
        // A room just made: nothing reads it yet (an edit's answer was stored as it came).
        if (!space) rememberSpace(queryClient, saved);
        void queryClient.invalidateQueries({ queryKey: spacesKeys.lists });
        onDone();
        if (space) return void toast.success(t("toast.saved"));
        if (response && "credentials" in response && saved.state === spaces.SpaceState.LIVE) {
          void navigate({ to: "/spaces/$spaceId", params: { spaceId: saved.id } });
          await adoptSpace(queryClient, saved, response.credentials);
        } else {
          toast.success(t("toast.scheduled"));
          void navigate({ to: "/spaces/$spaceId", params: { spaceId: saved.id } });
        }
      } catch (error) {
        toast.error(errorMessage(error, { namespace: "spaces" }));
      }
    },
  });
  const [mode, invitees] = useStore(form.store, (state) => [
    state.values.mode,
    state.values.invitees,
  ]);

  async function save(value: typeof form.state.values) {
    // Going live takes the microphone: a running call ends first, if the person agrees.
    if (!space && value.mode === "now" && !(await ensureAudioFocus())) return null;
    const at = value.mode === "later" ? momentOf(value.date, value.clock) : undefined;
    const when = at !== undefined ? fromDate(new Date(at)) : undefined;
    const shared = {
      title: value.title.trim(),
      tags: parseTags(value.tags),
      language: value.language === "none" ? "" : value.language,
    };
    if (!space)
      return spaceClient().createSpace({
        ...shared,
        audience: value.audience,
        scheduledAt: when,
        inviteeIds: value.invitees.map((user) => user.id),
      });
    return answerSpace(
      queryClient,
      space.id,
      spaceClient().updateSpace({
        spaceId: space.id,
        ...shared,
        setTags: true,
        // Who may come and when can only change while the room is still ahead.
        ...(upcoming ? { audience: value.audience, scheduledAt: when } : {}),
      }),
    );
  }

  return (
    <form.AppForm>
      <form.Form className="flex flex-col gap-5">
        <form.AppField
          name="title"
          validators={{ onChange: spaceTitleRule(config?.maxTitleLength || undefined) }}
        >
          {(field) => (
            <field.TextField
              namespace="spaces"
              label={t("form.title")}
              placeholder={t("form.titlePlaceholder")}
              maxLength={config?.maxTitleLength || SPACE_TITLE_MAX}
              autoFocus={!space}
            />
          )}
        </form.AppField>
        <form.AppField name="tags" validators={{ onChange: spaceTagsRule(maxTags) }}>
          {(field) => (
            <field.TextField
              live
              namespace="spaces"
              label={t("form.tags")}
              placeholder={t("form.tagsPlaceholder")}
              hint={t("form.tagsHint", { count: maxTags })}
            />
          )}
        </form.AppField>

        {(!space || upcoming) && (
          <form.AppField name="audience">
            {(field) => (
              <field.Control>
                {(audience: spaces.SpaceAudience, change) => (
                  <fieldset className="flex flex-col gap-1.5">
                    <legend className="mb-1.5 px-1 text-sm font-bold text-ink-soft">
                      {t("form.audience")}
                    </legend>
                    {AUDIENCES.map((option) => {
                      const chosen = audience === option;
                      return (
                        <label
                          key={option}
                          className={cn(
                            "flex cursor-pointer items-center gap-3 rounded-2xl border-2 px-4 py-3 transition-colors",
                            chosen
                              ? "border-ink bg-brand-soft"
                              : "border-line hover:border-ink-faint",
                          )}
                        >
                          <input
                            type="radio"
                            name="audience"
                            className="sr-only"
                            checked={chosen}
                            onChange={() => change(option)}
                          />
                          <span className="min-w-0 flex-1">
                            <AudienceLabel audience={option} className="text-sm text-ink" />
                            <span className="block text-xs text-ink-soft">
                              {t(
                                `form.audienceHint.${
                                  option === spaces.SpaceAudience.PUBLIC
                                    ? "public"
                                    : option === spaces.SpaceAudience.INVITED
                                      ? "invited"
                                      : "friends"
                                }`,
                              )}
                            </span>
                          </span>
                          <span
                            className={cn(
                              "size-5 shrink-0 rounded-full border-2",
                              chosen ? "border-ink bg-lime" : "border-line",
                            )}
                          />
                        </label>
                      );
                    })}
                  </fieldset>
                )}
              </field.Control>
            )}
          </form.AppField>
        )}

        <form.AppField name="language">
          {(field) => (
            <field.Control>
              {(language: Language, change) => (
                <SelectField<Language>
                  label={t("form.language")}
                  value={language}
                  onChange={change}
                  options={[
                    { value: "none", label: t("language.none") },
                    { value: "ja", label: t("language.ja") },
                    { value: "en", label: t("language.en") },
                  ]}
                />
              )}
            </field.Control>
          )}
        </form.AppField>

        {(!space || upcoming) && (
          <div className="flex flex-col gap-3">
            {!space && (
              <form.AppField name="mode">
                {(field) => (
                  <field.Control>
                    {(value: "now" | "later", change) => (
                      <Tabs<"now" | "later">
                        items={[
                          { value: "now", label: t("form.now") },
                          { value: "later", label: t("form.later") },
                        ]}
                        value={value}
                        onChange={change}
                        className="self-start"
                      />
                    )}
                  </field.Control>
                )}
              </form.AppField>
            )}
            {mode === "later" ? (
              <div className="grid grid-cols-2 gap-3">
                <form.AppField
                  name="date"
                  validators={{
                    onChangeListenTo: ["clock", "mode"],
                    onChange: ({ value, fieldApi }) =>
                      fieldApi.form.getFieldValue("mode") === "later"
                        ? reasonOf(
                            spaceStartRule(Date.now(), maxDays),
                            momentOf(value, fieldApi.form.getFieldValue("clock")),
                          )
                        : undefined,
                  }}
                >
                  {(field) => (
                    <field.TextField live namespace="spaces" type="date" label={t("form.date")} />
                  )}
                </form.AppField>
                <form.AppField name="clock">
                  {(field) => <field.TextField type="time" label={t("form.time")} />}
                </form.AppField>
                <p className="col-span-2 px-1 text-xs text-ink-faint">
                  {t("form.laterHint", { days: maxDays })}
                </p>
              </div>
            ) : (
              audioOff &&
              !space && (
                <p role="alert" className="px-1 text-sm font-bold text-danger">
                  {t("audioOff")}
                </p>
              )
            )}
          </div>
        )}

        {!space && (
          <form.AppField name="invitees">
            {(field) => (
              <div className="flex flex-col gap-1.5">
                <p className="px-1 text-sm font-bold text-ink-soft">{t("form.invitees")}</p>
                <div className="flex flex-wrap items-center gap-2">
                  {invitees.map((user) => (
                    <span
                      key={user.id}
                      className="inline-flex h-10 max-w-full items-center gap-2 rounded-full border-2 border-line bg-surface pr-1 pl-1.5"
                    >
                      <Avatar user={user} size="xs" />
                      <span className="truncate text-sm font-bold">
                        <PersonName user={user} />
                      </span>
                      <button
                        type="button"
                        aria-label={t("picker.remove", { name: user.displayName || user.handle })}
                        onClick={() =>
                          field.handleChange(invitees.filter((other) => other.id !== user.id))
                        }
                        className="grid size-7 shrink-0 place-items-center rounded-full text-ink-faint hover:bg-surface-2 hover:text-ink"
                      >
                        <X className="size-4" />
                      </button>
                    </span>
                  ))}
                  <button
                    type="button"
                    onClick={() => setPicking(true)}
                    className="inline-flex h-10 items-center gap-1.5 rounded-full border-2 border-dashed border-ink-faint px-4 text-sm font-bold text-ink-soft hover:border-ink hover:text-ink"
                  >
                    <Plus className="size-4" />
                    {t("form.addInvitees")}
                  </button>
                </div>
                <FriendPicker
                  open={picking}
                  onOpenChange={setPicking}
                  title={t("form.pickInvitees")}
                  initial={invitees.map((user) => user.id)}
                  confirmLabel={t("picker.confirm")}
                  onConfirm={(users) => {
                    field.handleChange(users);
                    setPicking(false);
                  }}
                />
              </div>
            )}
          </form.AppField>
        )}

        <form.SubmitButton size="lg" block disabled={!space && mode === "now" && audioOff}>
          {space ? t("form.save") : mode === "now" ? t("form.start") : t("form.schedule")}
        </form.SubmitButton>
      </form.Form>
    </form.AppForm>
  );
}
