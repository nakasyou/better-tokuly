import { useStore } from "@tanstack/react-form";
import { useMutation } from "@tanstack/react-query";
import { type identity, toDate } from "@tokuly/api";
import { currentPasswordRule } from "@tokuly/core/session/rules";
import { CalendarClock } from "lucide-react";
import { useState } from "react";
import { toast } from "sonner";
import { Button } from "#/components/ui/button";
import { Dialog } from "#/components/ui/dialog";
import { refuseFields, useAppForm } from "#/components/ui/form";
import { accountClient } from "#/lib/api";
import { errorMessage } from "#/lib/errors";
import { useTranslation } from "#/lib/use-translation";
import { FormPasswordField } from "../account/password-field";
import { adoptMe } from "../data";
import { Group } from "../shell/settings-page";

/**
 * Deleting the account. A request only schedules it: the account is erased
 * after the grace period, and can be kept by cancelling before that.
 */
export function DeletionCard({ me }: { me: identity.Me }) {
  const { t } = useTranslation("settings");
  const [asking, setAsking] = useState(false);

  if (me.deletionScheduledAt) {
    return (
      <Group title={t("data.deletion.title")}>
        <DeletionScheduled me={me} />
      </Group>
    );
  }

  return (
    <Group title={t("data.deletion.title")} lead={t("data.deletion.lead")}>
      <Button variant="danger" size="sm" onClick={() => setAsking(true)}>
        {t("data.deletion.start")}
      </Button>
      {asking && <DeletionDialog me={me} onClose={() => setAsking(false)} />}
    </Group>
  );
}

/** When the scheduled deletion happens, and the way to keep the account. */
export function DeletionScheduled({ me }: { me: identity.Me }) {
  const { t, i18n } = useTranslation("settings");
  const scheduled = toDate(me.deletionScheduledAt);

  const cancel = useMutation({
    mutationFn: () => accountClient().cancelAccountDeletion({}),
    onSuccess: () => {
      adoptMe({ ...me, deletionScheduledAt: undefined });
      toast.success(t("data.deletion.cancelled"));
    },
    onError: (error) => toast.error(errorMessage(error, { namespace: "settings" })),
  });

  if (!scheduled) return null;
  const daysLeft = Math.max(0, Math.ceil((scheduled.getTime() - Date.now()) / (24 * 3600 * 1000)));
  return (
    <>
      <div
        role="status"
        className="flex items-start gap-3 rounded-2xl bg-sun p-4 text-[#17122b]"
        data-testid="deletion-scheduled"
      >
        <CalendarClock className="mt-0.5 size-6 shrink-0" />
        <div className="min-w-0">
          <p className="font-black">
            {t("data.deletion.scheduled", {
              date: scheduled.toLocaleDateString(i18n.language, { dateStyle: "long" }),
            })}
          </p>
          <p className="mt-1 text-sm leading-relaxed">
            {t("data.deletion.scheduledBody", { count: daysLeft })}
          </p>
        </div>
      </div>
      <Button
        variant="lime"
        className="mt-4"
        loading={cancel.isPending}
        onClick={() => cancel.mutate()}
      >
        {t("data.deletion.cancel")}
      </Button>
    </>
  );
}

/** Asks for the reason, the password and the handle, then schedules the deletion. */
export function DeletionDialog({ me, onClose }: { me: identity.Me; onClose(): void }) {
  const { t } = useTranslation(["settings", "common"]);
  const handle = me.user?.handle ?? "";
  const form = useAppForm({
    defaultValues: { reason: "", password: "", typedHandle: "" },
    onSubmit: async ({ value, formApi }) => {
      try {
        const response = await accountClient().requestAccountDeletion({
          currentPassword: value.password,
          reason: value.reason.trim(),
        });
        adoptMe({ ...me, deletionScheduledAt: response.deletionScheduledAt });
        toast.success(t("settings:data.deletion.requested"));
        onClose();
      } catch (error) {
        const text = refuseFields(
          formApi,
          error,
          { INVALID_CREDENTIALS: "password" } as const,
          "settings",
        );
        if (text) toast.error(text);
      }
    },
  });
  // Typing the handle makes sure this is the account the person means to delete.
  const [confirmed, sending] = useStore(form.store, (state) => [
    state.values.typedHandle.trim().replace(/^@/, "").toLowerCase() === handle.toLowerCase(),
    state.isSubmitting,
  ]);

  return (
    <Dialog
      open
      onOpenChange={(open) => !open && !sending && onClose()}
      title={t("settings:data.deletion.dialogTitle")}
      description={t("settings:data.deletion.dialogLead")}
    >
      <form.AppForm>
        <form.Form className="flex flex-col gap-4">
          <ul className="flex list-disc flex-col gap-1 rounded-2xl bg-surface-2 py-3 pr-4 pl-8 text-sm leading-relaxed">
            <li>{t("settings:data.deletion.points.grace")}</li>
            <li>{t("settings:data.deletion.points.everything")}</li>
            <li>{t("settings:data.deletion.points.handle")}</li>
          </ul>
          {/* The server keeps the first 500 characters of the reason; it refuses none. */}
          <form.AppField name="reason">
            {(field) => (
              <field.TextArea
                label={t("settings:data.deletion.reason")}
                placeholder={t("settings:data.deletion.reasonPlaceholder")}
                rows={2}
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
          <form.AppField name="typedHandle">
            {(field) => (
              <field.TextField
                label={t("settings:data.deletion.typeHandle", { handle })}
                placeholder={handle}
                autoComplete="off"
                autoCapitalize="none"
                spellCheck={false}
              />
            )}
          </form.AppField>
          <div className="flex justify-end gap-2">
            <Button variant="ghost" onClick={onClose} disabled={sending}>
              {t("settings:data.deletion.keep")}
            </Button>
            <form.SubmitButton variant="danger" disabled={!confirmed}>
              {t("settings:data.deletion.confirm")}
            </form.SubmitButton>
          </div>
        </form.Form>
      </form.AppForm>
    </Dialog>
  );
}
