import { useStore } from "@tanstack/react-form";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import type { identity } from "@tokuly/api";
import { graphemes } from "@tokuly/core/format";
import { profileKeys } from "@tokuly/core/profile";
import { BIO_MAX, bioRule, displayNameRule, schoolNameRule } from "@tokuly/core/profile/rules";
import { toast } from "sonner";
import { HandleField, useHandleValidators } from "#/components/handle-field";
import { TextField } from "#/components/ui/field";
import { refuseFields, useAppForm } from "#/components/ui/form";
import { Skeleton } from "#/components/ui/page";
import { accountClient, profileClient } from "#/lib/api";
import { useTranslation } from "#/lib/use-translation";
import { adoptMe, keys } from "../data";
import { Group } from "../shell/settings-page";

/** Which form field an API reason belongs under. */
const FIELD_OF_REASON = {
  DISPLAY_NAME_INVALID: "displayName",
  HANDLE_INVALID: "handle",
  HANDLE_RESERVED: "handle",
  HANDLE_TAKEN: "handle",
  BIO_TOO_LONG: "bio",
  SCHOOL_NAME_INVALID: "schoolName",
} as const;

/** Name, handle, bio and school: the text on the profile. */
export function ProfileForm({ me }: { me: identity.Me }) {
  const { t, i18n } = useTranslation(["settings", "common"]);
  const queryClient = useQueryClient();
  const user = me.user;
  const currentHandle = user?.handle ?? "";

  // The school is not part of the account message; the profile carries it.
  const profile = useQuery({
    queryKey: keys.profile(currentHandle),
    queryFn: () => profileClient().getProfile({ by: { case: "handle", value: currentHandle } }),
    enabled: currentHandle !== "",
  });
  const savedSchool = profile.data?.profile?.schoolName ?? "";
  const handle = useHandleValidators(currentHandle);

  const save = useMutation({
    mutationFn: (changes: ProfileChanges) => accountClient().updateProfile(changes),
    onSuccess: (response, changes) => {
      const saved = response.me;
      adoptMe(saved);
      const newHandle = saved?.user?.handle ?? currentHandle;
      const previous = profile.data;
      if (previous?.profile) {
        queryClient.setQueryData(keys.profile(newHandle), {
          ...previous,
          profile: {
            ...previous.profile,
            user: saved?.user,
            bio: saved?.bio ?? "",
            schoolName: changes.schoolName ?? savedSchool,
          },
        });
      }
      // Show what the server stored (it trims); the form starts clean from there.
      form.reset({
        displayName: saved?.user?.displayName ?? "",
        handle: newHandle,
        bio: saved?.bio ?? "",
        schoolName: changes.schoolName ?? savedSchool,
      });
      void queryClient.invalidateQueries({ queryKey: profileKeys.profiles });
      toast.success(t("settings:profile.saved"));
    },
  });

  const form = useAppForm({
    defaultValues: {
      displayName: user?.displayName ?? "",
      handle: currentHandle,
      bio: me.bio,
      // Until the profile arrives; an untouched form takes the saved one then.
      schoolName: savedSchool,
    },
    onSubmit: async ({ value, formApi }) => {
      // The school counts as changed only once edited: it may have arrived after the form was touched.
      const schoolEdited = formApi.getFieldMeta("schoolName")?.isDirty === true;
      try {
        await save.mutateAsync(changesOf(value, me, savedSchool, schoolEdited));
      } catch (error) {
        const text = refuseFields(form, error, FIELD_OF_REASON, "settings");
        if (text) toast.error(text);
      }
    },
  });
  const changed = useStore(form.store, (state) => {
    const changes = changesOf(
      state.values,
      me,
      savedSchool,
      state.fieldMeta.schoolName?.isDirty === true,
    );
    return Object.values(changes).some((value) => value !== undefined);
  });
  const bio = useStore(form.store, (state) => graphemes(state.values.bio.trim()).length);
  const birthdate = me.birthdate ? new Date(`${me.birthdate}T00:00:00`) : undefined;

  return (
    <Group title={t("settings:profile.about.title")}>
      <form.AppForm>
        <form.Form className="flex flex-col gap-4">
          <form.AppField name="displayName" validators={{ onChange: displayNameRule }}>
            {(field) => (
              <field.TextField
                live
                namespace="settings"
                label={t("settings:profile.displayName.label")}
                hint={t("settings:profile.displayName.hint")}
                autoComplete="nickname"
              />
            )}
          </form.AppField>
          <form.AppField name="handle" validators={handle.validators}>
            {() => (
              <HandleField
                label={t("settings:profile.handle.label")}
                hint={t("settings:profile.handle.hint")}
                availableHint={t("settings:profile.handle.available")}
                available={handle.available}
                autoComplete="off"
              />
            )}
          </form.AppField>
          <form.AppField name="bio" validators={{ onChange: bioRule }}>
            {(field) => (
              <field.TextArea
                live
                namespace="settings"
                label={t("settings:profile.bio.label")}
                placeholder={t("settings:profile.bio.placeholder")}
                rows={4}
                hint={`${bio} / ${BIO_MAX}`}
              />
            )}
          </form.AppField>
          {profile.isPending ? (
            <Skeleton className="h-20" />
          ) : (
            <form.AppField name="schoolName" validators={{ onChange: schoolNameRule }}>
              {(field) => (
                <field.TextField
                  live
                  namespace="settings"
                  label={t("settings:profile.school.label")}
                  hint={t("settings:profile.school.hint")}
                  placeholder={t("settings:profile.school.placeholder")}
                  autoComplete="organization"
                />
              )}
            </form.AppField>
          )}
          {birthdate && (
            <TextField
              label={t("settings:profile.birthdate.label")}
              hint={t("settings:profile.birthdate.hint")}
              value={birthdate.toLocaleDateString(i18n.language, { dateStyle: "long" })}
              readOnly
              disabled
            />
          )}
          <form.SubmitButton className="self-end" disabled={!changed}>
            {t("common:actions.save")}
          </form.SubmitButton>
        </form.Form>
      </form.AppForm>
    </Group>
  );
}

type ProfileChanges = {
  displayName?: string;
  handle?: string;
  bio?: string;
  schoolName?: string;
};

/** What differs from the saved profile, trimmed as the server stores it. */
function changesOf(
  value: { displayName: string; handle: string; bio: string; schoolName: string },
  me: identity.Me,
  savedSchool: string,
  schoolEdited: boolean,
): ProfileChanges {
  const differs = (text: string, saved: string) => (text !== saved ? text : undefined);
  return {
    displayName: differs(value.displayName.trim(), me.user?.displayName ?? ""),
    handle: differs(value.handle, me.user?.handle ?? ""),
    bio: differs(value.bio.trim(), me.bio),
    schoolName: schoolEdited ? differs(value.schoolName.trim(), savedSchool) : undefined,
  };
}
