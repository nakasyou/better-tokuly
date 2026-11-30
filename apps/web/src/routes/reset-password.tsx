import { createFileRoute, Link } from "@tanstack/react-router";
import { resetPasswordRule } from "@tokuly/core/session/rules";
import { useState } from "react";
import { AuthLayout } from "#/components/auth-layout";
import { FormError, refuseFields, useAppForm } from "#/components/ui/form";
import { authClient } from "#/lib/api";
import { errorMessage } from "#/lib/errors";
import { useTranslation } from "#/lib/use-translation";

export const Route = createFileRoute("/reset-password")({
  validateSearch: (search): { token?: string } => ({
    token: typeof search.token === "string" ? search.token : undefined,
  }),
  component: ResetPassword,
});

/** Without a token: ask for the reset mail. With one: choose the new password. */
function ResetPassword() {
  const { t } = useTranslation("auth");
  const { token } = Route.useSearch();
  const [done, setDone] = useState(false);

  if (done) {
    return (
      <AuthLayout title={token ? t("reset.done") : t("reset.requestDone")}>
        <div className="flex flex-col items-center gap-5 text-center">
          <div className="text-6xl">{token ? "🔑" : "📮"}</div>
          <Link
            to="/login"
            className="pressable sticker inline-flex h-12 items-center rounded-full bg-brand px-6 font-black text-on-brand"
          >
            {t("signIn.submit")}
          </Link>
        </div>
      </AuthLayout>
    );
  }

  return (
    <AuthLayout
      title={token ? t("reset.title") : t("reset.requestTitle")}
      lead={token ? undefined : t("reset.requestLead")}
    >
      {token ? (
        <NewPasswordForm token={token} onDone={() => setDone(true)} />
      ) : (
        <RequestForm onDone={() => setDone(true)} />
      )}
    </AuthLayout>
  );
}

/** The new password, by `ResetPasswordRequest`'s rules; a refusal of it lands under it. */
function NewPasswordForm({ token, onDone }: { token: string; onDone(): void }) {
  const { t } = useTranslation("auth");
  const [error, setError] = useState<string>();
  const form = useAppForm({
    defaultValues: { newPassword: "" },
    onSubmit: async ({ value, formApi }) => {
      setError(undefined);
      try {
        await authClient().resetPassword({ token, newPassword: value.newPassword });
        onDone();
      } catch (refusal) {
        setError(refuseFields(formApi, refusal, PASSWORD_FIELD_OF_REASON));
      }
    },
  });
  return (
    <form.AppForm>
      <form.Form className="flex flex-col gap-4">
        <form.AppField name="newPassword" validators={{ onChange: resetPasswordRule }}>
          {(field) => (
            <field.TextField
              label={t("signUp.password")}
              hint={t("signUp.passwordHint")}
              type="password"
              autoComplete="new-password"
              autoFocus
            />
          )}
        </form.AppField>
        <FormError error={error} />
        <form.SubmitButton size="lg" block>
          {t("reset.submit")}
        </form.SubmitButton>
      </form.Form>
    </form.AppForm>
  );
}

/** Asking for the reset mail. The address is not checked here: the server's answer says what is wrong. */
function RequestForm({ onDone }: { onDone(): void }) {
  const { t } = useTranslation("auth");
  const [error, setError] = useState<string>();
  const form = useAppForm({
    defaultValues: { email: "" },
    onSubmit: async ({ value }) => {
      setError(undefined);
      try {
        await authClient().requestPasswordReset({ email: value.email });
        onDone();
      } catch (refusal) {
        setError(errorMessage(refusal));
      }
    },
  });
  return (
    <form.AppForm>
      <form.Form className="flex flex-col gap-4">
        <form.AppField name="email">
          {(field) => (
            <field.TextField
              label={t("signUp.email")}
              // Text with the e-mail keyboard: the browser's own check of `type="email"` refuses
              // addresses the server takes (quoted local parts).
              type="text"
              inputMode="email"
              autoCapitalize="none"
              spellCheck={false}
              autoComplete="email"
              autoFocus
            />
          )}
        </form.AppField>
        <FormError error={error} />
        <form.SubmitButton size="lg" block>
          {t("reset.requestSubmit")}
        </form.SubmitButton>
      </form.Form>
    </form.AppForm>
  );
}

/** Which field a refusal of the server belongs under. */
const PASSWORD_FIELD_OF_REASON = {
  PASSWORD_TOO_SHORT: "newPassword",
  PASSWORD_TOO_LONG: "newPassword",
  PASSWORD_TOO_WEAK: "newPassword",
} as const;
