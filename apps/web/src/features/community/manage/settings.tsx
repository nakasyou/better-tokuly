import { useStore } from "@tanstack/react-form";
import { useMutation, useQueryClient } from "@tanstack/react-query";
import { useNavigate } from "@tanstack/react-router";
import { community } from "@tokuly/api";
import { can, communityKeys, refreshMembership, storeCommunity } from "@tokuly/core/community";
import { useState } from "react";
import { toast } from "sonner";
import { Button } from "#/components/ui/button";
import { ConfirmDialog } from "#/components/ui/confirm";
import { TextField } from "#/components/ui/field";
import { refuseFields, useAppForm } from "#/components/ui/form";
import { errorMessage } from "#/lib/errors";
import { useTranslation } from "#/lib/use-translation";
import { communityClient, NS } from "../api";
import {
  CommunityFields,
  draftFields,
  draftOf,
  draftQuestions,
  draftRules,
  draftTags,
  FIELD_OF_REASON,
} from "../community-form";
import { Notice, SectionTitle } from "../parts";

/** The community's profile, rules, join questions, visibility and switches; closing it for good. */
export function SettingsSection({ community: c }: { community: community.Community }) {
  const { t } = useTranslation(NS);
  const navigate = useNavigate();
  const queryClient = useQueryClient();
  const [closing, setClosing] = useState(false);
  const [confirmHandle, setConfirmHandle] = useState("");

  const form = useAppForm({
    defaultValues: draftOf(c),
    onSubmit: async ({ value, formApi }) => {
      try {
        const { community: next } = await communityClient().updateCommunity({
          communityId: c.id,
          ...draftFields(value),
          tags: { values: draftTags(value) },
          rules: { rules: draftRules(value) },
          joinQuestions: { values: draftQuestions(value) },
          iconAssetId: value.icon === undefined ? undefined : (value.icon?.assetId ?? ""),
          bannerAssetId: value.banner === undefined ? undefined : (value.banner?.assetId ?? ""),
        });
        if (!next) return;
        storeCommunity(queryClient, next);
        void queryClient.invalidateQueries({ queryKey: communityKeys.my });
        formApi.reset(draftOf(next));
        toast.success(t("saved"));
        // A new handle is a new address.
        if (next.handle !== c.handle)
          void navigate({
            to: "/g/$handle/manage/$section",
            params: { handle: next.handle, section: "settings" },
            replace: true,
          });
      } catch (error) {
        const text = refuseFields(formApi, error, FIELD_OF_REASON, NS);
        if (text) toast.error(text);
      }
    },
  });
  const visibility = useStore(form.store, (state) => state.values.visibility);

  const close = useMutation({
    mutationFn: () => communityClient().deleteCommunity({ communityId: c.id }),
    onSuccess: () => {
      queryClient.removeQueries({ queryKey: communityKeys.community(c.handle) });
      refreshMembership(queryClient, c.id);
      toast(t("manage.settings.closed"));
      void navigate({ to: "/communities" });
    },
    onError: (error) => toast.error(errorMessage(error, { namespace: NS })),
  });

  return (
    <div>
      {visibility !== c.visibility && (
        <Notice tone="warn" className="mb-4">
          {t("manage.settings.visibilityChange")}
        </Notice>
      )}
      <form.AppForm>
        <form.Form>
          <CommunityFields form={form} current={c} />
          <form.SubmitButton block size="lg" className="mt-6">
            {t("save")}
          </form.SubmitButton>
        </form.Form>
      </form.AppForm>
      {can(c, community.Permission.DELETE_COMMUNITY) && (
        <>
          <SectionTitle>{t("manage.settings.danger")}</SectionTitle>
          <div className="rounded-card border-2 border-danger p-4">
            <p className="font-bold">{t("manage.settings.close")}</p>
            <p className="mt-1 text-sm text-ink-soft">{t("manage.settings.closeBody")}</p>
            <Button variant="danger" size="sm" className="mt-3" onClick={() => setClosing(true)}>
              {t("manage.settings.close")}
            </Button>
          </div>
          <ConfirmDialog
            open={closing}
            onOpenChange={(open) => {
              setClosing(open);
              setConfirmHandle("");
            }}
            title={t("manage.settings.closeTitle", { name: c.name })}
            description={t("manage.settings.closeConfirm", { handle: c.handle })}
            confirmLabel={t("manage.settings.close")}
            danger
            loading={close.isPending}
            onConfirm={() => confirmHandle.trim() === c.handle && close.mutate()}
          >
            <TextField
              aria-label={t("form.handle")}
              value={confirmHandle}
              placeholder={c.handle}
              autoCapitalize="off"
              autoComplete="off"
              onChange={(event) => setConfirmHandle(event.target.value)}
            />
          </ConfirmDialog>
        </>
      )}
    </div>
  );
}
