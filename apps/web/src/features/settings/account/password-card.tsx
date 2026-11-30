import { useQueryClient } from "@tanstack/react-query";
import type { identity } from "@tokuly/api";
import { changePasswordRule, currentPasswordRule } from "@tokuly/core/session/rules";
import { toast } from "sonner";
import { refuseFields, useAppForm } from "#/components/ui/form";
import { accountClient } from "#/lib/api";
import { useTranslation } from "#/lib/use-translation";
import { keys, refreshMe } from "../data";
import { Group } from "../shell/settings-page";
import { FormPasswordField } from "./password-field";

/** Which field a refusal of the server belongs under. */
const FIELD_OF_REASON = {
  INVALID_CREDENTIALS: "current",
  PASSWORD_TOO_SHORT: "next",
  PASSWORD_TOO_LONG: "next",
  PASSWORD_TOO_WEAK: "next",
} as const;

/** Changes the password, or sets the first one for an account that only has passkeys. */
export function PasswordCard({ me }: { me: identity.Me }) {
  const { t } = useTranslation("settings");
  const queryClient = useQueryClient();
  const hadPassword = me.hasPassword;

  const form = useAppForm({
    defaultValues: { current: "", next: "" },
    onSubmit: async ({ value, formApi }) => {
      try {
        await accountClient().changePassword({
          currentPassword: hadPassword ? value.current : "",
          newPassword: value.next,
        });
        formApi.reset();
        toast.success(hadPassword ? t("account.password.changed") : t("account.password.created"));
        // The server signed every other device out.
        void queryClient.invalidateQueries({ queryKey: keys.sessions });
        await refreshMe().catch(() => {});
      } catch (failure) {
        const text = refuseFields(formApi, failure, FIELD_OF_REASON, "settings");
        if (text) toast.error(text);
      }
    },
  });

  return (
    <Group
      title={t("account.password.title")}
      lead={hadPassword ? t("account.password.lead") : t("account.password.leadNone")}
    >
      <form.AppForm>
        <form.Form className="flex flex-col gap-4">
          {/* Lets password managers file the new password under the right account. */}
          <input
            type="text"
            name="username"
            autoComplete="username"
            value={me.user?.handle ?? ""}
            readOnly
            hidden
          />
          {hadPassword && (
            <form.AppField name="current" validators={{ onChange: currentPasswordRule }}>
              {() => (
                <FormPasswordField
                  namespace="settings"
                  label={t("account.password.current")}
                  autoComplete="current-password"
                />
              )}
            </form.AppField>
          )}
          <form.AppField name="next" validators={{ onChange: changePasswordRule }}>
            {() => (
              <FormPasswordField
                namespace="settings"
                label={t("account.password.new")}
                hint={t("account.password.newHint")}
                autoComplete="new-password"
              />
            )}
          </form.AppField>
          <form.SubmitButton className="self-end">
            {hadPassword ? t("account.password.submit") : t("account.password.submitNone")}
          </form.SubmitButton>
        </form.Form>
      </form.AppForm>
    </Group>
  );
}
