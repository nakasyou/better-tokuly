import { useStore } from "@tanstack/react-form";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useNavigate } from "@tanstack/react-router";
import { common, media, video } from "@tokuly/api";
import { ImagePlus, Plus, Star, Trash2, X } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { toast } from "sonner";
import type * as v from "valibot";
import { type HandleCheck, HandleField, useHandleValidators } from "#/components/handle-field";
import { Button } from "#/components/ui/button";
import { Dialog } from "#/components/ui/dialog";
import { TextField } from "#/components/ui/field";
import { reasonOf, refuseFields, useAppForm } from "#/components/ui/form";
import { EmptyState, Page, Skeleton } from "#/components/ui/page";
import { SelectField } from "#/components/ui/select";
import { Spinner } from "#/components/ui/spinner";
import { cn } from "#/lib/cn";
import { errorMessage } from "#/lib/errors";
import { uploadAndProcess } from "#/lib/upload";
import { useTranslation } from "#/lib/use-translation";
import { channelClient, useMyChannels, videoKeys } from "../api";
import {
  CHANNEL_LINKS_MAX,
  CHANNEL_NAME_MAX,
  channelDescriptionRule,
  channelNameRule,
  LINK_TITLE_MAX,
  linkTitleRule,
  linkUrlRule,
} from "./rules";
import { FormSection, selectStudioChannel } from "./shared";
import { useSetDefaultChannel } from "./studio-home";

const NO_TRAILER = "none";

interface ArtDraft {
  /** What the form shows: the stored image, or a preview of the file just chosen. */
  url: string;
  /** A newly uploaded asset; `""` asks to remove the stored image; undefined leaves it as it is. */
  assetId?: string;
  uploading: boolean;
}

/** `/studio/channels/new`: the first step of becoming a creator. */
export function NewChannelScreen() {
  const { t } = useTranslation("video");
  const channels = useMyChannels();
  const full = channels.data && channels.data.channels.length >= channels.data.maxChannels;
  return (
    <Page title={t("studio.channel.newTitle")} back="/studio">
      {full ? (
        <EmptyState
          emoji="🖐️"
          title={t("studio.channel.limit", { count: channels.data?.maxChannels ?? 5 })}
          body={t("studio.channel.limitBody")}
        />
      ) : (
        <ChannelForm />
      )}
    </Page>
  );
}

/** `/studio/channels/<id>`: everything about one of the person's channels. */
export function EditChannelScreen({ channelId }: { channelId: string }) {
  const { t } = useTranslation("video");
  const channels = useMyChannels();
  const channel = channels.data?.channels.find(
    (candidate) => candidate.summary?.id === channelId || candidate.summary?.handle === channelId,
  );
  return (
    <Page title={t("studio.channel.editTitle")} back="/studio">
      {channels.isPending ? (
        <Skeleton className="h-96 rounded-card" />
      ) : channel ? (
        <ChannelForm key={channel.summary?.id} channel={channel} />
      ) : (
        <EmptyState emoji="📡" title={t("channel.notFound")} />
      )}
    </Page>
  );
}

/** Which field a refusal of the server belongs under (a link's row is not said: those show as a toast). */
const FIELD_OF_REASON = {
  CHANNEL_NAME_INVALID: "name",
  HANDLE_INVALID: "handle",
  HANDLE_RESERVED: "handle",
  HANDLE_TAKEN: "handle",
  CHANNEL_DESCRIPTION_TOO_LONG: "description",
} as const;

/** Whether a channel handle is free (channels have a namespace of their own): the reason it is not. */
const channelHandle: HandleCheck = async (handle, signal) => {
  const result = await channelClient().checkChannelHandle({ handle }, { signal });
  return result.available ? undefined : result.reason || "HANDLE_INVALID";
};

/** A link row's rule, unless the whole row is left empty (it is then dropped, not sent). */
const linkPart =
  (rule: v.GenericSchema, other: "title" | "url", index: number) =>
  ({
    value,
    fieldApi,
  }: {
    value: string;
    fieldApi: { form: { getFieldValue(name: `links[${number}].${"title" | "url"}`): string } };
  }) =>
    !value.trim() && !fieldApi.form.getFieldValue(`links[${index}].${other}`).trim()
      ? undefined
      : reasonOf(rule, value);

function ChannelForm({ channel }: { channel?: video.Channel }) {
  const { t } = useTranslation("video");
  const queryClient = useQueryClient();
  const navigate = useNavigate();
  const summary = channel?.summary;
  const [deleting, setDeleting] = useState(false);
  const setDefault = useSetDefaultChannel();
  const handle = useHandleValidators(summary?.handle, channelHandle);

  const publicVideos = useQuery({
    queryKey: videoKeys.channelVideos(
      summary?.id ?? "",
      video.ChannelVideoSort.NEWEST,
      video.VideoOrigin.UNSPECIFIED,
    ),
    queryFn: () =>
      channelClient().listChannelVideos({ channelId: summary?.id ?? "", page: { limit: 50 } }),
    enabled: Boolean(summary),
  });

  const form = useAppForm({
    defaultValues: {
      name: summary?.name ?? "",
      handle: summary?.handle ?? "",
      description: channel?.description ?? "",
      links: channel?.links.map((link) => ({ title: link.title, url: link.url })) ?? [],
      icon: { url: summary?.icon?.url ?? "", uploading: false } as ArtDraft,
      banner: { url: channel?.banner?.url ?? "", uploading: false } as ArtDraft,
      trailer: channel?.trailerVideoId || NO_TRAILER,
    },
    onSubmit: async ({ value, formApi }) => {
      const links = value.links
        .map((link) => ({ title: link.title.trim(), url: link.url.trim() }))
        .filter((link) => link.title || link.url);
      try {
        if (channel && summary) {
          await channelClient().updateChannel({
            channelId: summary.id,
            name: value.name.trim(),
            handle: value.handle !== summary.handle ? value.handle : undefined,
            description: value.description.trim(),
            iconAssetId: value.icon.assetId,
            bannerAssetId: value.banner.assetId,
            links: { links },
            trailerVideoId: value.trailer === NO_TRAILER ? "" : value.trailer,
          });
          toast.success(t("studio.channel.saved"));
        } else {
          const response = await channelClient().createChannel({
            name: value.name.trim(),
            handle: value.handle,
            description: value.description.trim(),
            iconAssetId: value.icon.assetId ?? "",
            bannerAssetId: value.banner.assetId ?? "",
            links,
          });
          toast.success(t("studio.channel.created"));
          if (response.channel?.summary) selectStudioChannel(response.channel.summary.id);
        }
        void queryClient.invalidateQueries({ queryKey: videoKeys.channels });
        void navigate({ to: "/studio" });
      } catch (error) {
        const text = refuseFields(formApi, error, FIELD_OF_REASON, "video");
        if (text) toast.error(text);
      }
    },
  });
  const [links, uploading, trailer] = useStore(form.store, (state) => [
    state.values.links,
    state.values.icon.uploading || state.values.banner.uploading,
    state.values.trailer,
  ]);

  return (
    <form.AppForm>
      <form.Form className="flex flex-col gap-5">
        {!channel && (
          <p className="px-1 text-sm leading-relaxed text-ink-soft">
            {t("studio.channel.newLead")}
          </p>
        )}

        <FormSection title={t("studio.channel.basics")}>
          <form.AppField name="name" validators={{ onChange: channelNameRule }}>
            {(field) => (
              <field.TextField
                live
                namespace="video"
                label={t("studio.channel.name")}
                maxLength={CHANNEL_NAME_MAX}
                placeholder={t("studio.channel.namePlaceholder")}
              />
            )}
          </form.AppField>
          <form.AppField name="handle" validators={handle.validators}>
            {() => (
              <HandleField
                label={t("studio.channel.handleLabel")}
                hint={t("studio.channel.handle.hint")}
                availableHint={t("studio.channel.handle.available")}
                available={handle.available}
                autoComplete="off"
                placeholder="yuru_games"
                namespace="video"
              />
            )}
          </form.AppField>
          <form.AppField name="description" validators={{ onChange: channelDescriptionRule }}>
            {(field) => (
              <field.TextArea
                live
                namespace="video"
                label={t("studio.channel.description")}
                placeholder={t("studio.channel.descriptionPlaceholder")}
              />
            )}
          </form.AppField>
        </FormSection>

        <FormSection title={t("studio.channel.art")} lead={t("studio.channel.artLead")}>
          <div className="flex flex-col gap-4 sm:flex-row">
            <form.AppField name="icon">
              {(field) => (
                <field.Control>
                  {(icon: ArtDraft, change) => (
                    <ArtField
                      label={t("studio.channel.icon")}
                      shape="icon"
                      purpose={media.AssetPurpose.CHANNEL_ICON}
                      draft={icon}
                      onChange={change}
                    />
                  )}
                </field.Control>
              )}
            </form.AppField>
            <form.AppField name="banner">
              {(field) => (
                <field.Control>
                  {(banner: ArtDraft, change) => (
                    <ArtField
                      label={t("studio.channel.banner")}
                      shape="banner"
                      purpose={media.AssetPurpose.CHANNEL_BANNER}
                      draft={banner}
                      onChange={change}
                    />
                  )}
                </field.Control>
              )}
            </form.AppField>
          </div>
        </FormSection>

        <FormSection title={t("studio.channel.links")} lead={t("studio.channel.linksLead")}>
          <form.AppField name="links" mode="array">
            {(list) => (
              <>
                {links.map((_, index) => (
                  <div key={index} className="flex items-start gap-2">
                    <div className="grid min-w-0 flex-1 gap-2 sm:grid-cols-[10rem_minmax(0,1fr)]">
                      <form.AppField
                        name={`links[${index}].title`}
                        validators={{
                          onChangeListenTo: [`links[${index}].url`],
                          onChange: linkPart(linkTitleRule, "url", index),
                        }}
                      >
                        {(field) => (
                          <field.TextField
                            namespace="video"
                            aria-label={t("studio.channel.linkTitle")}
                            maxLength={LINK_TITLE_MAX}
                            placeholder={t("studio.channel.linkTitle")}
                          />
                        )}
                      </form.AppField>
                      <form.AppField
                        name={`links[${index}].url`}
                        validators={{
                          onChangeListenTo: [`links[${index}].title`],
                          onChange: linkPart(linkUrlRule, "title", index),
                        }}
                      >
                        {(field) => (
                          <field.TextField
                            namespace="video"
                            aria-label={t("studio.channel.linkUrl")}
                            type="url"
                            inputMode="url"
                            placeholder="https://"
                          />
                        )}
                      </form.AppField>
                    </div>
                    <Button
                      variant="ghost"
                      size="icon"
                      aria-label={t("studio.channel.removeLink")}
                      onClick={() => list.removeValue(index)}
                    >
                      <X className="size-5" />
                    </Button>
                  </div>
                ))}
                {links.length < CHANNEL_LINKS_MAX && (
                  <Button
                    variant="secondary"
                    className="self-start"
                    icon={<Plus className="size-4" />}
                    onClick={() => list.pushValue({ title: "", url: "" })}
                  >
                    {t("studio.channel.addLink")}
                  </Button>
                )}
              </>
            )}
          </form.AppField>
        </FormSection>

        {channel && summary && (
          <FormSection title={t("studio.channel.featured")} lead={t("studio.channel.featuredLead")}>
            <form.AppField name="trailer">
              {(field) => (
                <SelectField
                  label={t("studio.channel.trailer")}
                  value={trailer}
                  onChange={field.handleChange}
                  options={[
                    { value: NO_TRAILER, label: t("studio.channel.noTrailer") },
                    ...(publicVideos.data?.videos ?? [])
                      .filter((entry) => entry.visibility === common.Visibility.PUBLIC)
                      .map((entry) => ({ value: entry.shortId, label: entry.title })),
                    // A trailer set earlier stays selectable even when it is not among the newest fifty.
                    ...(trailer !== NO_TRAILER &&
                    !publicVideos.data?.videos.some((entry) => entry.shortId === trailer)
                      ? [{ value: trailer, label: trailer }]
                      : []),
                  ]}
                />
              )}
            </form.AppField>
            {!channel.viewer?.isDefault && (
              <div className="flex flex-wrap items-center gap-3 rounded-2xl bg-surface-2 p-3">
                <p className="min-w-0 flex-1 text-sm leading-relaxed text-ink-soft">
                  {t("studio.channel.defaultLead")}
                </p>
                <Button
                  variant="secondary"
                  icon={<Star className="size-4" />}
                  loading={setDefault.isPending}
                  onClick={() => setDefault.mutate(summary.id)}
                >
                  {t("studio.channel.makeDefault")}
                </Button>
              </div>
            )}
          </FormSection>
        )}

        <div className="flex justify-end">
          {/* An image still uploading would be left out of what is saved. */}
          <form.SubmitButton size="lg" disabled={uploading}>
            {channel ? t("actions.save") : t("studio.channel.create")}
          </form.SubmitButton>
        </div>

        {channel && summary && (
          <section className="rounded-card border-2 border-dashed border-danger p-4">
            <h2 className="font-black text-danger">{t("studio.channel.dangerTitle")}</h2>
            <p className="mt-1 text-sm leading-relaxed text-ink-soft">
              {t("studio.channel.dangerLead")}
            </p>
            <Button
              variant="danger"
              className="mt-3"
              icon={<Trash2 className="size-4" />}
              onClick={() => setDeleting(true)}
            >
              {t("studio.channel.delete")}
            </Button>
            <DeleteChannelDialog
              open={deleting}
              onOpenChange={setDeleting}
              channelId={summary.id}
              handle={summary.handle}
              name={summary.name}
            />
          </section>
        )}
      </form.Form>
    </form.AppForm>
  );
}

/** An image of the channel: choose a file, see it at once, take it away again. */
function ArtField({
  label,
  shape,
  purpose,
  draft,
  onChange,
}: {
  label: string;
  shape: "icon" | "banner";
  purpose: media.AssetPurpose;
  draft: ArtDraft;
  onChange(draft: ArtDraft): void;
}) {
  const { t } = useTranslation("video");
  const input = useRef<HTMLInputElement>(null);
  // The preview is a blob URL of this page: release it when it is replaced or the form goes away.
  const preview = draft.url.startsWith("blob:") ? draft.url : undefined;
  useEffect(() => () => void (preview && URL.revokeObjectURL(preview)), [preview]);

  const choose = async (file: File) => {
    const previous = draft;
    const url = URL.createObjectURL(file);
    onChange({ url, uploading: true });
    try {
      const asset = await uploadAndProcess(file, { purpose });
      onChange({ url, assetId: asset.id, uploading: false });
    } catch (error) {
      onChange(previous);
      toast.error(errorMessage(error, { namespace: "video" }));
    }
  };

  return (
    <div className={cn("flex flex-col gap-1.5", shape === "banner" && "min-w-0 flex-1")}>
      <span className="px-1 text-sm font-bold text-ink-soft">{label}</span>
      <div
        className={cn(
          "relative overflow-hidden border-2 border-line bg-surface-2",
          shape === "icon" ? "size-28 rounded-[1.6rem]" : "aspect-[4/1] w-full rounded-2xl",
        )}
      >
        {draft.url ? (
          <img src={draft.url} alt="" className="size-full object-cover" />
        ) : (
          <span className="grid size-full place-items-center text-ink-faint">
            <ImagePlus className="size-7" />
          </span>
        )}
        {draft.uploading && (
          <span className="absolute inset-0 grid place-items-center bg-overlay text-white">
            <Spinner className="size-6" />
          </span>
        )}
      </div>
      <div className="flex gap-2">
        <Button
          variant="secondary"
          size="sm"
          icon={<ImagePlus className="size-4" />}
          disabled={draft.uploading}
          onClick={() => input.current?.click()}
        >
          {draft.url ? t("studio.channel.changeImage") : t("studio.channel.chooseImage")}
        </Button>
        {draft.url && !draft.uploading && (
          <Button
            variant="ghost"
            size="sm"
            onClick={() => onChange({ url: "", assetId: "", uploading: false })}
          >
            {t("studio.channel.removeImage")}
          </Button>
        )}
      </div>
      <input
        ref={input}
        type="file"
        accept="image/png,image/jpeg,image/webp"
        className="hidden"
        aria-label={label}
        onChange={(event) => {
          const file = event.target.files?.[0];
          event.target.value = "";
          if (file) void choose(file);
        }}
      />
    </div>
  );
}

/** Deleting a channel takes its videos with it: the handle has to be typed to go through with it. */
function DeleteChannelDialog({
  open,
  onOpenChange,
  channelId,
  handle,
  name,
}: {
  open: boolean;
  onOpenChange(open: boolean): void;
  channelId: string;
  handle: string;
  name: string;
}) {
  const { t } = useTranslation("video");
  const queryClient = useQueryClient();
  const navigate = useNavigate();
  const [typed, setTyped] = useState("");
  const remove = useMutation({
    mutationFn: () => channelClient().deleteChannel({ channelId }),
    onSuccess: () => {
      void queryClient.invalidateQueries({ queryKey: videoKeys.all });
      toast.success(t("studio.channel.deleted"));
      onOpenChange(false);
      void navigate({ to: "/studio" });
    },
    onError: (error) => toast.error(errorMessage(error, { namespace: "video" })),
  });
  const matches = typed.trim().replace(/^@/, "").toLowerCase() === handle;
  return (
    <Dialog
      open={open}
      onOpenChange={onOpenChange}
      title={t("studio.channel.confirmDelete", { name })}
      description={t("studio.channel.confirmDeleteBody")}
      footer={
        <>
          <Button variant="ghost" onClick={() => onOpenChange(false)}>
            {t("actions.cancel")}
          </Button>
          <Button
            variant="danger"
            disabled={!matches}
            loading={remove.isPending}
            onClick={() => remove.mutate()}
          >
            {t("studio.channel.delete")}
          </Button>
        </>
      }
    >
      <TextField
        label={t("studio.channel.typeHandle", { handle })}
        value={typed}
        autoCapitalize="none"
        spellCheck={false}
        placeholder={handle}
        onChange={(event) => setTyped(event.target.value)}
      />
    </Dialog>
  );
}
