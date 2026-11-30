import { startAuthentication } from "@simplewebauthn/browser";
import { useStore } from "@tanstack/react-form";
import { createFileRoute, Link, useNavigate } from "@tanstack/react-router";
import { totpOrRecoveryCodeRule } from "@tokuly/core/session/rules";
import { KeyRound } from "lucide-react";
import { useState } from "react";
import { AuthLayout } from "#/components/auth-layout";
import { Button } from "#/components/ui/button";
import { FormError, refuseFields, useAppForm } from "#/components/ui/form";
import { DeviceAccountsOnLogin, enterAccount, usePasskeysAvailable } from "#/features/settings";
import { api, authClient } from "#/lib/api";
import { errorMessage } from "#/lib/errors";
import { parseRedirect } from "#/lib/redirect";
import { useTranslation } from "#/lib/use-translation";

export const Route = createFileRoute("/login")({
  // `add`: sign in to another account beside the one in use (account switching).
  validateSearch: (search): { redirect?: string; add?: boolean } => ({
    redirect: parseRedirect(search.redirect),
    add: search.add === true || search.add === "true" || undefined,
  }),
  component: Login,
});

/** A refusal of the second step: a wrong code is the code field's; a wrong password is the form's. */
const FIELD_OF_REASON = { INVALID_TOTP: "totpCode" } as const;

function Login() {
  const { t } = useTranslation("auth");
  const navigate = useNavigate();
  const { redirect, add } = Route.useSearch();
  const { t: ta } = useTranslation("accounts");
  const addAccount = add === true;
  /** The second step: the account asks for a code. */
  const [needsTotp, setNeedsTotp] = useState(false);
  const [error, setError] = useState<string>();
  const [passkeyBusy, setPasskeyBusy] = useState(false);
  const passkeys = usePasskeysAvailable();

  const finish = async () => {
    // A new account beside others starts the app over as that account.
    if (addAccount) return enterAccount();
    await navigate({ to: redirect ?? "/map", replace: true });
  };

  // Which of two fields was wrong is not said (`INVALID_CREDENTIALS`): it shows under the form.
  const form = useAppForm({
    defaultValues: { identifier: "", password: "", totpCode: "" },
    onSubmit: async ({ value, formApi }) => {
      setError(undefined);
      try {
        const response = await authClient().signIn({ ...value, addAccount });
        if (response.mfaRequired) return setNeedsTotp(true);
        await api().session.adopt(response);
        await finish();
      } catch (refusal) {
        setError(refuseFields(formApi, refusal, FIELD_OF_REASON));
      }
    },
  });
  const submitting = useStore(form.store, (state) => state.isSubmitting);
  /** The server's own check is that both are given; the words say which one is missing. */
  const required = (text: string) => (value: string) => (value.trim() ? undefined : text);

  async function signInWithPasskey() {
    setPasskeyBusy(true);
    setError(undefined);
    try {
      const begin = await authClient().beginPasskeySignIn({});
      const credential = await startAuthentication({ optionsJSON: JSON.parse(begin.optionsJson) });
      const response = await authClient().finishPasskeySignIn({
        challengeId: begin.challengeId,
        credentialJson: JSON.stringify(credential),
        addAccount,
      });
      await api().session.adopt(response);
      await finish();
    } catch (e) {
      // Dismissing the browser's passkey sheet is not an error worth showing.
      if (!(e instanceof Error && e.name === "NotAllowedError")) setError(errorMessage(e));
    } finally {
      setPasskeyBusy(false);
    }
  }

  return (
    <AuthLayout
      title={needsTotp ? t("signIn.totpTitle") : addAccount ? ta("addTitle") : t("signIn.title")}
      lead={needsTotp ? t("signIn.totpHint") : addAccount ? ta("addLead") : undefined}
      footer={
        <>
          {t("signIn.noAccount")}{" "}
          {/* Whoever came from a public page comes back to it, whichever way they get an account. */}
          <Link
            to="/signup"
            search={{ redirect, add: add || undefined }}
            className="font-black text-brand underline-offset-4 hover:underline"
          >
            {t("signIn.toSignUp")}
          </Link>
        </>
      }
    >
      {!addAccount && !needsTotp && <DeviceAccountsOnLogin />}
      <form.AppForm>
        <form.Form className="flex flex-col gap-4">
          {needsTotp ? (
            <form.AppField name="totpCode" validators={{ onChange: totpOrRecoveryCodeRule }}>
              {(field) => (
                <field.TextField
                  label={t("signIn.totpCode")}
                  inputMode="numeric"
                  autoComplete="one-time-code"
                  autoFocus
                />
              )}
            </form.AppField>
          ) : (
            <>
              <form.AppField
                name="identifier"
                validators={{
                  onChange: ({ value }) => required(t("signIn.identifierRequired"))(value),
                }}
              >
                {(field) => (
                  <field.TextField
                    label={t("signIn.identifier")}
                    autoComplete="username webauthn"
                    autoCapitalize="none"
                    spellCheck={false}
                  />
                )}
              </form.AppField>
              <form.AppField
                name="password"
                validators={{
                  // Not trimmed: a password may begin or end with a space.
                  onChange: ({ value }) => (value ? undefined : t("signIn.passwordRequired")),
                }}
              >
                {(field) => (
                  <field.TextField
                    label={t("signIn.password")}
                    type="password"
                    autoComplete="current-password"
                  />
                )}
              </form.AppField>
            </>
          )}
          <FormError error={error} />
          <form.SubmitButton size="lg" block disabled={passkeyBusy}>
            {t("signIn.submit")}
          </form.SubmitButton>
          {!needsTotp && (
            <>
              {passkeys && (
                <Button
                  variant="secondary"
                  block
                  icon={<KeyRound className="size-4" />}
                  loading={passkeyBusy}
                  disabled={submitting}
                  onClick={signInWithPasskey}
                >
                  {t("signIn.passkey")}
                </Button>
              )}
              <Link
                to="/reset-password"
                className="text-center text-sm font-bold text-ink-soft underline-offset-4 hover:underline"
              >
                {t("signIn.forgot")}
              </Link>
            </>
          )}
        </form.Form>
      </form.AppForm>
    </AuthLayout>
  );
}
