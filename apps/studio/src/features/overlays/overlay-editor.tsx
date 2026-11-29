import { useMutation, useQueryClient } from "@tanstack/react-query";
import { live } from "@tokuly/api";
import { liveKeys, overlayKindKey, overlaySettings } from "@tokuly/core/live";
import { RefreshCw, Trash2 } from "lucide-react";
import { useState } from "react";
import { useTranslation } from "react-i18next";
import { toast } from "sonner";
import { Button } from "#/components/button";
import { ConfirmDialog } from "#/components/dialog";
import { SecretField } from "#/components/secret-field";
import { overlayClient } from "#/lib/api";
import { onServer } from "#/lib/config";
import { errorMessage } from "#/lib/errors";
import { SelectInput, TextInput } from "./fields";
import { SettingsFields } from "./settings-fields";

const { OverlayKind, AlertKind } = live;

const fail = (error: unknown) => toast.error(errorMessage(error));

/**
 * One widget: the URL for OBS, the widget itself as OBS shows it (its own
 * page, which follows every save and shows test alerts), and its options.
 */
export function OverlayEditor({
  overlay,
  presets,
  channelId,
}: {
  overlay: live.Overlay;
  presets: live.OverlayPreset[];
  channelId: string;
}) {
  const { t, i18n } = useTranslation("live");
  const studio = useTranslation("studio").t;
  const queryClient = useQueryClient();
  const [name, setName] = useState(overlay.name);
  const [preset, setPreset] = useState(overlay.preset);
  const [customCss, setCustomCss] = useState(overlay.customCss);
  const [settings, setSettings] = useState(() => overlaySettings(overlay));
  const [dirty, setDirty] = useState(false);
  const [deleting, setDeleting] = useState(false);
  const [rotating, setRotating] = useState(false);
  const edit =
    <T,>(setter: (value: T) => void) =>
    (value: T) => {
      setter(value);
      setDirty(true);
    };
  const kindKey = overlayKindKey(overlay.kind);
  const kindPresets = presets.filter((candidate) => candidate.kind === overlay.kind);

  const store = (next: live.Overlay | undefined) => {
    if (!next) return;
    queryClient.setQueryData<live.Overlay[]>(liveKeys.overlays(channelId), (current) =>
      current?.map((existing) => (existing.id === next.id ? next : existing)),
    );
  };
  const save = useMutation({
    mutationFn: (resetGoal: boolean) =>
      overlayClient().updateOverlay({
        overlayId: overlay.id,
        name: name.trim(),
        preset,
        customCss,
        settings,
        resetGoal,
      }),
    onSuccess: (response, resetGoal) => {
      store(response.overlay);
      setDirty(false);
      toast.success(t(resetGoal ? "overlays.goalReset" : "overlays.saved"));
    },
    onError: fail,
  });
  const rotate = useMutation({
    mutationFn: () => overlayClient().rotateOverlayToken({ overlayId: overlay.id }),
    onSuccess: (response) => {
      store(response.overlay);
      setRotating(false);
      toast.success(t("overlays.rotated"));
    },
    onError: fail,
  });
  const remove = useMutation({
    mutationFn: () => overlayClient().deleteOverlay({ overlayId: overlay.id }),
    onSuccess: () => {
      queryClient.setQueryData<live.Overlay[]>(liveKeys.overlays(channelId), (current) =>
        current?.filter((existing) => existing.id !== overlay.id),
      );
      setDeleting(false);
      toast.success(t("overlays.deleted"));
    },
    onError: fail,
  });
  const test = useMutation({
    mutationFn: (kind: live.AlertKind) => overlayClient().sendTestAlert({ channelId, kind }),
    onSuccess: (response) =>
      toast.success(t("overlays.testSent", { count: response.overlayCount })),
    onError: fail,
  });

  return (
    <div
      className="grid items-start gap-6 lg:grid-cols-[minmax(0,1fr)_minmax(0,1fr)]"
      data-testid="overlay-editor"
    >
      <div className="flex flex-col gap-4 lg:sticky lg:top-6">
        <SecretField
          label={t("overlays.url")}
          value={overlay.url}
          shown={studio("overlays.urlHidden")}
          secret
          testId="overlay-url"
        />
        <p className="-mt-3 text-xs font-bold text-danger">{t("overlays.urlHint")}</p>
        <section className="flex flex-col gap-2">
          <h3 className="text-sm font-black">{t("overlays.preview")}</h3>
          <div
            className="overflow-hidden rounded-2xl border-2 border-ink"
            // A checkerboard stands for whatever the broadcast shows behind the widget.
            style={{
              background:
                "repeating-conic-gradient(#5b5670 0% 25%, #3d3852 0% 50%) 50% / 24px 24px",
            }}
          >
            {onServer(overlay.url) ? (
              <iframe
                // A new URL is a new page; the same one follows saves by itself.
                key={overlay.url}
                src={overlay.url}
                title={t("overlays.preview")}
                className="block aspect-video w-full [color-scheme:light]"
                sandbox="allow-scripts allow-same-origin"
                referrerPolicy="no-referrer"
                data-testid="overlay-preview"
              />
            ) : (
              <p
                className="flex aspect-video items-center justify-center p-6 text-center text-sm font-bold text-white"
                data-testid="overlay-preview-elsewhere"
              >
                {studio("overlays.previewElsewhere")}
              </p>
            )}
          </div>
          <p className="text-xs text-ink-soft">{studio("overlays.previewLead")}</p>
        </section>
        {overlay.kind === OverlayKind.ALERT_BOX && (
          <div className="flex flex-wrap gap-2">
            {(
              [
                [AlertKind.GIFT, "gift"],
                [AlertKind.SUBSCRIBER, "subscriber"],
                [AlertKind.RAID, "raid"],
              ] as const
            ).map(([alertKind, key]) => (
              <Button
                key={key}
                variant="secondary"
                size="sm"
                disabled={test.isPending}
                onClick={() => test.mutate(alertKind)}
              >
                {t(`overlays.test.${key}`)}
              </Button>
            ))}
          </div>
        )}
      </div>

      <div className="flex flex-col gap-5">
        <TextInput
          label={t("overlays.name")}
          value={name}
          maxLength={50}
          onChange={(event) => edit(setName)(event.target.value)}
        />
        <SelectInput
          label={t("overlays.preset")}
          value={preset}
          onChange={edit(setPreset)}
          options={kindPresets.map((candidate) => ({
            value: candidate.id,
            label:
              (i18n.language.startsWith("ja") ? candidate.name?.ja : candidate.name?.en) ||
              candidate.id,
          }))}
        />
        <SettingsFields settings={settings} onChange={edit(setSettings)} />
        <label className="flex flex-col gap-1.5 text-sm font-bold">
          {t("overlays.customCss")}
          <textarea
            className="min-h-32 rounded-control border-2 border-line bg-surface p-3 font-mono text-sm font-medium focus:border-brand"
            value={customCss}
            maxLength={50_000}
            spellCheck={false}
            onChange={(event) => edit(setCustomCss)(event.target.value)}
          />
          <span className="text-xs font-medium text-ink-soft">{t("overlays.customCssHint")}</span>
        </label>
        <div className="flex flex-wrap items-center gap-2">
          <Button
            loading={save.isPending && !save.variables}
            disabled={!dirty || !name.trim()}
            onClick={() => save.mutate(false)}
          >
            {t("common:actions.save")}
          </Button>
          {overlay.kind === OverlayKind.GOAL && (
            <Button variant="secondary" onClick={() => save.mutate(true)}>
              {t("overlays.resetGoal")}
            </Button>
          )}
          <span className="flex-1" />
          <Button variant="ghost" size="sm" icon={<RefreshCw />} onClick={() => setRotating(true)}>
            {t("overlays.rotate")}
          </Button>
          <Button
            variant="ghost"
            size="sm"
            className="text-danger"
            icon={<Trash2 />}
            onClick={() => setDeleting(true)}
          >
            {t("common:actions.delete")}
          </Button>
        </div>
      </div>

      <ConfirmDialog
        open={rotating}
        onClose={() => setRotating(false)}
        title={t("overlays.rotateTitle")}
        description={t("overlays.rotateBody")}
        confirmLabel={t("overlays.rotate")}
        loading={rotate.isPending}
        onConfirm={() => rotate.mutate()}
      />
      <ConfirmDialog
        open={deleting}
        onClose={() => setDeleting(false)}
        title={t("overlays.deleteTitle", { name: overlay.name || t(`overlays.kinds.${kindKey}`) })}
        description={t("overlays.deleteBody")}
        confirmLabel={t("common:actions.delete")}
        loading={remove.isPending}
        onConfirm={() => remove.mutate()}
      />
    </div>
  );
}
