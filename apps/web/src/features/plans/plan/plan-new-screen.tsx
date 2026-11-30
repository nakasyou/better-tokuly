import { useQueryClient } from "@tanstack/react-query";
import { useNavigate } from "@tanstack/react-router";
import { EMPTY_FORM, formFromDraft, toCreateRequest } from "@tokuly/core/plans";
import { useState } from "react";
import { toast } from "sonner";
import { refuseFields, useAppForm } from "#/components/ui/form";
import { Page } from "#/components/ui/page";
import { useTranslation } from "#/lib/use-translation";
import { planClient, rememberPlan, useFriends } from "../api";
import { planTimeZone } from "../dates";
import { type PlanDraft, takePlanDraft } from "../draft";
import { PLAN_FIELD_OF_REASON, PlanFields } from "./plan-form";

/** `/plans/new`: a new plan, empty or started from somewhere else ("あそぼ!", a day of the calendar). */
export function PlanNewScreen() {
  const { t } = useTranslation("plans");
  const navigate = useNavigate();
  const queryClient = useQueryClient();
  const friends = useFriends();
  const [draft] = useState<PlanDraft | null>(() => takePlanDraft());

  // Until the person types, the form follows the draft (its invitees appear once the friends are
  // known): an untouched form takes new default values.
  const friendUsers = (friends.data ?? []).flatMap((friend) => (friend.user ? [friend.user] : []));
  const form = useAppForm({
    defaultValues: draft ? formFromDraft(draft, friendUsers, planTimeZone()) : EMPTY_FORM,
    onSubmit: async ({ value, formApi }) => {
      try {
        const { plan } = await planClient().createPlan(toCreateRequest(value, planTimeZone()));
        rememberPlan(queryClient, plan);
        toast.success(t("plan.created"));
        if (plan)
          void navigate({ to: "/plans/$planId", params: { planId: plan.id }, replace: true });
      } catch (error) {
        const text = refuseFields(formApi, error, PLAN_FIELD_OF_REASON, "plans");
        if (text) toast.error(text);
      }
    },
  });

  return (
    <Page title={t("plan.newTitle")} back="/plans">
      <form.AppForm>
        <form.Form className="flex flex-col gap-6">
          <PlanFields form={form} withInvitees />
          <form.SubmitButton size="lg" block>
            {t("plan.create")}
          </form.SubmitButton>
        </form.Form>
      </form.AppForm>
    </Page>
  );
}
