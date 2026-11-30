import { useStore } from "@tanstack/react-form";
import { useMutation } from "@tanstack/react-query";
import type { identity } from "@tokuly/api";
import { currentPasswordRule, emailRule } from "@tokuly/core/session/rules";
import { BadgeCheck, MailWarning } from "lucide-react";
import { useState } from "react";
import { toast } from "sonner";
import { Button } from "#/components/ui/button";
import { Dialog } from "#/components/ui/dialog";
import { refuseFields, useAppForm } from "#/components/ui/form";
import { accountClient, authClient } from "#/lib/api";
import { errorMessage } from "#/lib/errors";
import { useTranslation } from "#/lib/use-translation";
import { Group, StateChip } from "../shell/settings-page";
import { FormPasswordField } from "./password-field";

/** The sign-in email: whether it is verified, sending the verification mail again, changing it. */
export function EmailCard({ me }: { me: identity.Me }) {
  const { t } = useTranslation("settings");
  const [changing, setChanging] = useState(false);
  // A requested change only applies once the new address is verified.
  const [pendingEmail, setPendingEmail] = useState<string | null>(null);

  const resend = useMutation({
    mutationFn: () => authClient().requestEmailVerification({}),
    onSuccess: () => toast.success(t("account.email.verificationSent", { email: me.email })),
    onError: (error) => toast.error(errorMessage(error, { namespace: "settings" })),
  });

  return (
    <Group title={t("account.email.title")}>
      <div className="flex flex-wrap items-center gap-x-3 gap-y-2">
        <p
          className="min-w-0 break-all text-lg font-black leading-snug"
          data-testid="account-email"
        >
          {me.email}
        </p>
        {me.emailVerified ? (
          <StateChip tone="good" icon={<BadgeCheck />}>
            {t("account.email.verified")}
          </StateChip>
        ) : (
          <StateChip tone="warn" icon={<MailWarning />}>
            {t("account.email.unverified")}
          </StateChip>
        )}
      </div>
      {!me.emailVerified && (
        <p className="mt-2 text-sm leading-relaxed text-ink-soft">
          {t("account.email.unverifiedLead")}
        </p>
      )}
      {pendingEmail && pendingEmail !== me.email && (
        <p
          role="status"
          className="mt-3 rounded-2xl bg-brand-soft px-4 py-3 text-sm font-bold leading-relaxed"
        >
          {t("account.email.changePending", { email: pendingEmail })}
        </p>
      )}
      <div className="mt-4 flex flex-wrap gap-2">
        {!me.emailVerified && (
          <Button
            size="sm"
            variant="lime"
            loading={resend.isPending}
            onClick={() => resend.mutate()}
          >
            {t("account.email.resend")}
          </Button>
        )}
        <Button size="sm" variant="secondary" onClick={() => setChanging(true)}>
          {t("account.email.change")}
        </Button>
      </div>
      {changing && (
        <ChangeEmailDialog
          me={me}
          onClose={() => setChanging(false)}
          onRequested={(email) => {
            setPendingEmail(email);
            setChanging(false);
          }}
        />
      )}
    </Group>
  );
}

/** Which field a refusal of the server belongs under. */
const EMAIL_FIELD_OF_REASON = {
  INVALID_CREDENTIALS: "password",
  EMAIL_INVALID: "email",
  EMAIL_TAKEN: "email",
  EMAIL_UNCHANGED: "email",
} as const;

function ChangeEmailDialog({
  me,
  onClose,
  onRequested,
}: {
  me: identity.Me;
  onClose(): void;
  onRequested(email: string): void;
}) {
  const { t } = useTranslation(["settings", "common"]);
  const form = useAppForm({
    defaultValues: { email: "", password: "" },
    onSubmit: async ({ value, formApi }) => {
      try {
        await accountClient().changeEmail({
          newEmail: value.email.trim(),
          currentPassword: value.password,
        });
        toast.success(t("settings:account.email.changeSent"));
        onRequested(value.email.trim().toLowerCase());
      } catch (failure) {
        const text = refuseFields(formApi, failure, EMAIL_FIELD_OF_REASON, "settings");
        if (text) toast.error(text);
      }
    },
  });
  const sending = useStore(form.store, (state) => state.isSubmitting);

  return (
    <Dialog
      open
      onOpenChange={(open) => !open && onClose()}
      title={t("settings:account.email.changeTitle")}
      description={t("settings:account.email.changeLead")}
    >
      <form.AppForm>
        <form.Form className="flex flex-col gap-4">
          <form.AppField name="email" validators={{ onChange: emailRule }}>
            {(field) => (
              <field.TextField
                namespace="settings"
                label={t("settings:account.email.newEmail")}
                // Text with the e-mail keyboard: the browser's own check of `type="email"` refuses
                // addresses the server takes; `emailRule` is the server's own.
                type="text"
                inputMode="email"
                autoCapitalize="none"
                spellCheck={false}
                autoComplete="email"
                autoFocus
              />
            )}
          </form.AppField>
          {me.hasPassword && (
            <form.AppField name="password" validators={{ onChange: currentPasswordRule }}>
              {() => (
                <FormPasswordField
                  namespace="settings"
                  label={t("settings:account.password.current")}
                  autoComplete="current-password"
                />
              )}
            </form.AppField>
          )}
          <div className="flex justify-end gap-2">
            <Button variant="ghost" onClick={onClose} disabled={sending}>
              {t("common:actions.cancel")}
            </Button>
            <form.SubmitButton>{t("settings:account.email.changeSubmit")}</form.SubmitButton>
          </div>
        </form.Form>
      </form.AppForm>
    </Dialog>
  );
}
