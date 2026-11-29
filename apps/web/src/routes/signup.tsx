import { createFileRoute, Link, useNavigate } from "@tanstack/react-router";
import { DISPLAY_NAME_MAX, displayNameRule } from "@tokuly/core/profile/rules";
import {
  acceptTermsRule,
  birthdateRule,
  emailRule,
  newPasswordRule,
} from "@tokuly/core/session/rules";
import { format } from "date-fns";
import { useState } from "react";
import { AuthLayout } from "#/components/auth-layout";
import { HandleField, useHandleValidators } from "#/components/handle-field";
import { FormError, refuseFields, useAppForm } from "#/components/ui/form";
import { enterAccount } from "#/features/settings";
import { api, authClient } from "#/lib/api";
import { parseRedirect } from "#/lib/redirect";
import { useTranslation } from "#/lib/use-translation";

export const Route = createFileRoute("/signup")({
  // `redirect`: where a visitor of a public page (`/q/<handle>`, `/join/party/<code>`,
  // `/share/<token>`) goes back to once the account exists; the map otherwise.
  validateSearch: (search): { invite?: string; redirect?: string; add?: boolean } => ({
    add: search.add === true || search.add === "true" || undefined,
    invite: typeof search.invite === "string" ? search.invite : undefined,
    redirect: parseRedirect(search.redirect),
  }),
  component: SignUp,
});

/** Which field an API reason belongs under; any other refusal shows above the button. */
const FIELD_OF_REASON = {
  DISPLAY_NAME_INVALID: "displayName",
  HANDLE_INVALID: "handle",
  HANDLE_RESERVED: "handle",
  HANDLE_TAKEN: "handle",
  EMAIL_INVALID: "email",
  EMAIL_TAKEN: "email",
  PASSWORD_TOO_SHORT: "password",
  PASSWORD_TOO_LONG: "password",
  PASSWORD_TOO_WEAK: "password",
  BIRTHDATE_INVALID: "birthdate",
  AGE_RESTRICTED: "birthdate",
} as const;

function SignUp() {
  const { t } = useTranslation("auth");
  const navigate = useNavigate();
  const { invite, redirect, add } = Route.useSearch();
  const [error, setError] = useState<string>();
  const handle = useHandleValidators();
  const today = format(new Date(), "yyyy-MM-dd");

  const form = useAppForm({
    defaultValues: {
      displayName: "",
      handle: "",
      email: "",
      password: "",
      birthdate: "",
      acceptTerms: false,
    },
    onSubmit: async ({ value }) => {
      setError(undefined);
      try {
        const response = await authClient().signUp({
          ...value,
          inviteCode: invite ?? "",
          addAccount: add === true,
          client: {
            locale: navigator.language,
            timeZone: Intl.DateTimeFormat().resolvedOptions().timeZone,
          },
        });
        if (add) return enterAccount();
        await api().session.adopt(response);
        await navigate({ to: redirect ?? "/map", replace: true });
      } catch (e) {
        setError(refuseFields(form, e, FIELD_OF_REASON));
      }
    },
  });

  return (
    <AuthLayout
      title={t("signUp.title")}
      footer={
        <>
          {t("signUp.haveAccount")}{" "}
          <Link
            to="/login"
            search={{ redirect, add: add || undefined }}
            className="font-black text-brand underline-offset-4 hover:underline"
          >
            {t("signUp.toSignIn")}
          </Link>
        </>
      }
    >
      <form.AppForm>
        <form.Form className="flex flex-col gap-4">
          <form.AppField name="displayName" validators={{ onChange: displayNameRule }}>
            {(field) => (
              <field.TextField
                label={t("signUp.displayName")}
                hint={t("signUp.displayNameHint")}
                autoComplete="nickname"
                maxLength={DISPLAY_NAME_MAX}
              />
            )}
          </form.AppField>
          <form.AppField name="handle" validators={handle.validators}>
            {() => (
              <HandleField
                label={t("signUp.handle")}
                hint={t("signUp.handleHint")}
                availableHint={t("signUp.handleAvailable")}
                available={handle.available}
                autoComplete="username"
              />
            )}
          </form.AppField>
          <form.AppField name="email" validators={{ onChange: emailRule }}>
            {(field) => (
              <field.TextField label={t("signUp.email")} type="email" autoComplete="email" />
            )}
          </form.AppField>
          <form.AppField name="password" validators={{ onChange: newPasswordRule }}>
            {(field) => (
              <field.TextField
                label={t("signUp.password")}
                hint={t("signUp.passwordHint")}
                type="password"
                autoComplete="new-password"
              />
            )}
          </form.AppField>
          <form.AppField name="birthdate" validators={{ onChange: birthdateRule(today) }}>
            {(field) => (
              <field.TextField
                label={t("signUp.birthdate")}
                hint={t("signUp.birthdateHint")}
                type="date"
                autoComplete="bday"
              />
            )}
          </form.AppField>
          <form.AppField name="acceptTerms" validators={{ onChange: acceptTermsRule }}>
            {(field) => <field.Checkbox>{t("signUp.terms")}</field.Checkbox>}
          </form.AppField>
          <FormError error={error} />
          <form.SubmitButton size="lg" block>
            {t("signUp.submit")}
          </form.SubmitButton>
        </form.Form>
      </form.AppForm>
    </AuthLayout>
  );
}
