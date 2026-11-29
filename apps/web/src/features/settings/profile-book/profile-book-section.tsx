import { useStore } from "@tanstack/react-form";
import { useMutation, useQuery } from "@tanstack/react-query";
import { common, create, identity, maxItems, media, social } from "@tokuly/api";
import {
  CARD_ANSWER_MAX,
  CARD_QUESTION_MAX,
  cardAnswerRule,
  cardQuestionRule,
  LINK_TITLE_MAX,
  linkTitleRule,
  linkUrlRule,
  longBioRule,
  mbtiRule,
  OSHI_NAME_MAX,
  oshiEmojiRule,
  oshiNameRule,
  oshiUrlRule,
  PRONOUNS_MAX,
  pronounsRule,
  TAG_NAME_MAX,
  tagNameRule,
} from "@tokuly/core/profile/rules";
import {
  ArrowDown,
  ArrowUp,
  BadgeCheck,
  EyeOff,
  ImagePlus,
  Music,
  Plus,
  RefreshCw,
  Trash2,
} from "lucide-react";
import { type ReactNode, useState } from "react";
import { toast } from "sonner";
import { Button } from "#/components/ui/button";
import { Chip } from "#/components/ui/card";
import { TextField } from "#/components/ui/field";
import { reasonOf, refuseFields, useAppForm } from "#/components/ui/form";
import { SelectField } from "#/components/ui/select";
import { SwitchRow } from "#/components/ui/switch";
import { accountClient, api, profileClient } from "#/lib/api";
import { errorMessage } from "#/lib/errors";
import { uploadAndProcess } from "#/lib/upload";
import { useTranslation } from "#/lib/use-translation";
import { useMe } from "#/stores/session";
import { adoptMe } from "../data";
import { Group, SettingsPage } from "../shell/settings-page";

// How many of each the API takes (the requests' rules).
const MAX_CARDS = maxItems(identity.ProfileQaCardListSchema, "items") ?? Infinity;
const MAX_OSHI = maxItems(identity.OshiListSchema, "items") ?? Infinity;
const MAX_TAGS = maxItems(identity.ProfileTagListSchema, "items") ?? Infinity;
const MAX_LINKS = maxItems(identity.ProfileLinkListSchema, "items") ?? Infinity;

type VisibilityName = "PUBLIC" | "FOLLOWERS" | "FRIENDS" | "CLOSE_FRIENDS" | "PRIVATE";
/** The audiences of the social graph, widest first (a locked account's "public" is its followers). */
const AUDIENCES: VisibilityName[] = ["PUBLIC", "FOLLOWERS", "FRIENDS", "CLOSE_FRIENDS", "PRIVATE"];
type Field = keyof Omit<identity.ProfileFieldVisibility, "$typeName" | "$unknown">;

const BLOOD_TYPES = ["UNSPECIFIED", "A", "B", "O", "AB"] as const;
const STYLES = ["UNSPECIFIED", "POP", "PASTEL", "NEON", "MONO", "NIGHT"] as const;
const CATEGORIES = [
  "MUSIC",
  "GAMES",
  "FOOD",
  "ANIME_MANGA",
  "SPORTS",
  "MOVIES_TV",
  "BOOKS",
  "FASHION",
  "OTHER",
] as const;
type Category = (typeof CATEGORIES)[number];

/** The name of a stored audience; anything not offered here reads as the narrowest. */
const visibilityName = (value: common.Visibility): VisibilityName => {
  const name = common.Visibility[value] as VisibilityName | undefined;
  return name && AUDIENCES.includes(name) ? name : "PRIVATE";
};

/** A card's audience as one select value: an audience name, or `circle:<id>`. */
const cardAudienceValue = (audience: common.AudienceRef | undefined): string =>
  audience?.visibility === common.Visibility.CIRCLE && audience.circleId
    ? `circle:${audience.circleId}`
    : visibilityName(audience?.visibility ?? common.Visibility.PUBLIC);

const cardAudienceRef = (value: string): common.AudienceRef =>
  value.startsWith("circle:")
    ? create(common.AudienceRefSchema, {
        visibility: common.Visibility.CIRCLE,
        circleId: value.slice(7),
      })
    : create(common.AudienceRefSchema, { visibility: common.Visibility[value as VisibilityName] });

const NS = "profileBook";

/**
 * Saves one or more parts of the プロフ帳 and puts the result into the
 * session. A refusal is thrown, for the part's form to place (`refused`).
 */
function useSave() {
  const { t } = useTranslation(NS);
  const me = useMe();
  return async (patch: Partial<identity.UpdateProfileExtrasRequest>) => {
    const response = await accountClient().updateProfileExtras(
      create(identity.UpdateProfileExtrasRequestSchema, patch),
    );
    if (me) adoptMe({ ...me, extras: response.extras });
    toast.success(t("saved"));
    return response;
  };
}

/** A refusal of a save: under the field it is about, or as a toast (a row of a list). */
function refused<Name extends string>(
  form: Parameters<typeof refuseFields<Name>>[0],
  error: unknown,
  fieldOf: Partial<Record<string, Name>> = {},
) {
  const text = refuseFields(form, error, fieldOf, NS);
  if (text) toast.error(text);
}

/** The audience picker shown beside a field. */
function AudienceSelect({
  value,
  onChange,
  label,
}: {
  value: common.Visibility;
  onChange(next: common.Visibility): void;
  label: string;
}) {
  const { t } = useTranslation(NS);
  return (
    <SelectField<VisibilityName>
      label={label}
      value={visibilityName(value)}
      onChange={(next) => onChange(common.Visibility[next])}
      options={AUDIENCES.map((name) => ({ value: name, label: t(`audience.${name}`) }))}
    />
  );
}

/**
 * The プロフ帳 editor: MBTI, blood type, pronouns, the long bio, theme,
 * 推し, favourite things, links, the pinned song and question cards, each
 * with who sees it. Every part is a form of its own, saved on its own, with
 * the server's rules (`@tokuly/core/profile/rules`).
 */
export function ProfileBookSection() {
  const { t } = useTranslation(NS);
  const me = useMe();
  const extras = me?.extras ?? create(identity.ProfileExtrasSchema);
  if (!me) return null;
  return (
    <SettingsPage title={t("title")}>
      <p className="mb-6 px-1 text-sm leading-relaxed text-ink-soft">{t("lead")}</p>
      <AboutGroup key={`about-${extras.mbti}-${extras.pronouns}`} extras={extras} />
      <CardsGroup extras={extras} />
      <OshiGroup extras={extras} />
      <TagsGroup extras={extras} />
      <LinksGroup extras={extras} />
      <SongGroup extras={extras} />
    </SettingsPage>
  );
}

type Audiences = Record<Field, common.Visibility>;

/** The audiences of a stored visibility (or the defaults), as a plain object. */
function audiencesOf(v: identity.ProfileFieldVisibility | undefined): Audiences {
  const d = everyonePublic();
  if (!v) return d;
  const pick = (field: Field) => v[field] || d[field];
  return {
    mbti: pick("mbti"),
    bloodType: pick("bloodType"),
    pronouns: pick("pronouns"),
    zodiac: pick("zodiac"),
    oshi: pick("oshi"),
    tags: pick("tags"),
    links: pick("links"),
    longBio: pick("longBio"),
    pinnedSong: pick("pinnedSong"),
  };
}

function everyonePublic(): Audiences {
  const p = common.Visibility.PUBLIC;
  return {
    mbti: p,
    bloodType: p,
    pronouns: p,
    zodiac: common.Visibility.PRIVATE,
    oshi: p,
    tags: p,
    links: p,
    longBio: p,
    pinnedSong: p,
  };
}

/** The stored audiences with one list's changed: what a list part saves with itself. */
const visibilityWith = (
  extras: identity.ProfileExtras,
  field: Field,
  audience: common.Visibility,
) =>
  create(identity.ProfileFieldVisibilitySchema, {
    ...audiencesOf(extras.visibility),
    [field]: audience,
  });

/** The audience a list part starts from. */
const audienceOf = (extras: identity.ProfileExtras, field: Field) =>
  extras.visibility?.[field] ?? common.Visibility.PUBLIC;

// ───────────────────────────── About ─────────────────────────────

const ABOUT_FIELD_OF_REASON = {
  MBTI_INVALID: "mbti",
  PRONOUNS_INVALID: "pronouns",
  LONG_BIO_TOO_LONG: "longBio",
} as const;

function AboutGroup({ extras }: { extras: identity.ProfileExtras }) {
  const { t } = useTranslation(NS);
  const save = useSave();
  const form = useAppForm({
    defaultValues: {
      mbti: extras.mbti,
      blood: identity.BloodType[extras.bloodType] ?? "UNSPECIFIED",
      pronouns: extras.pronouns,
      longBio: extras.longBio,
      color: extras.theme?.color ?? "",
      style: identity.ProfileThemeStyle[extras.theme?.style ?? 0] ?? "UNSPECIFIED",
      visibility: audiencesOf(extras.visibility),
    },
    onSubmit: async ({ value, formApi }) => {
      try {
        await save({
          mbti: value.mbti.trim().toUpperCase(),
          bloodType: identity.BloodType[value.blood as keyof typeof identity.BloodType],
          pronouns: value.pronouns.trim(),
          longBio: value.longBio,
          theme: create(identity.ProfileThemeSchema, {
            color: value.color,
            style:
              identity.ProfileThemeStyle[value.style as keyof typeof identity.ProfileThemeStyle],
          }),
          visibility: create(identity.ProfileFieldVisibilitySchema, value.visibility),
        });
      } catch (error) {
        refused(formApi, error, ABOUT_FIELD_OF_REASON);
      }
    },
  });
  const row = (field: Field, control: ReactNode) => (
    <div className="grid gap-2 sm:grid-cols-[1fr_11rem] sm:items-end">
      {control}
      <form.AppField name={`visibility.${field}`}>
        {(audience) => (
          <audience.Control>
            {(value: common.Visibility, change) => (
              <AudienceSelect label={t("whoSees")} value={value} onChange={change} />
            )}
          </audience.Control>
        )}
      </form.AppField>
    </div>
  );
  return (
    <Group title={t("about.title")} lead={t("about.lead")}>
      <form.AppForm>
        <form.Form>
          <div className="flex flex-col gap-4">
            {row(
              "mbti",
              <form.AppField name="mbti" validators={{ onChange: mbtiRule }}>
                {(field) => (
                  <field.TextField
                    namespace={NS}
                    label={t("about.mbti")}
                    hint={t("about.mbtiHint")}
                    maxLength={6}
                    autoCapitalize="characters"
                  />
                )}
              </form.AppField>,
            )}
            {row(
              "bloodType",
              <form.AppField name="blood">
                {(field) => (
                  <field.Control>
                    {(blood: string, change) => (
                      <SelectField<string>
                        label={t("about.bloodType")}
                        value={blood}
                        onChange={change}
                        options={BLOOD_TYPES.map((b) => ({ value: b, label: t(`blood.${b}`) }))}
                      />
                    )}
                  </field.Control>
                )}
              </form.AppField>,
            )}
            {row(
              "pronouns",
              <form.AppField name="pronouns" validators={{ onChange: pronounsRule }}>
                {(field) => (
                  <field.TextField
                    live
                    namespace={NS}
                    label={t("about.pronouns")}
                    hint={t("about.pronounsHint")}
                    maxLength={PRONOUNS_MAX}
                  />
                )}
              </form.AppField>,
            )}
            {row(
              "zodiac",
              <p className="px-1 pb-3 text-sm font-bold">
                {t("about.zodiac")}{" "}
                <span className="text-ink-soft">
                  {extras.zodiac
                    ? t(`zodiac.${identity.Zodiac[extras.zodiac]}`)
                    : t("about.zodiacNone")}
                </span>
              </p>,
            )}
            {row(
              "longBio",
              <form.AppField name="longBio" validators={{ onChange: longBioRule }}>
                {(field) => (
                  <field.TextArea
                    live
                    namespace={NS}
                    label={t("about.longBio")}
                    hint={t("about.longBioHint")}
                    rows={5}
                  />
                )}
              </form.AppField>,
            )}
            <div className="grid gap-2 sm:grid-cols-2">
              <form.AppField name="color">
                {(field) => (
                  <field.Control>
                    {(color: string, change) => (
                      <TextField
                        label={t("about.color")}
                        type="color"
                        value={color || "#7c5cff"}
                        onChange={(e) => change(e.target.value)}
                      />
                    )}
                  </field.Control>
                )}
              </form.AppField>
              <form.AppField name="style">
                {(field) => (
                  <field.Control>
                    {(style: string, change) => (
                      <SelectField<string>
                        label={t("about.style")}
                        value={style}
                        onChange={change}
                        options={STYLES.map((s) => ({ value: s, label: t(`style.${s}`) }))}
                      />
                    )}
                  </field.Control>
                )}
              </form.AppField>
            </div>
            <p className="px-1 text-xs text-ink-faint">{t("about.audienceNote")}</p>
          </div>
          <div className="mt-4 flex justify-end">
            <form.SubmitButton>{t("save")}</form.SubmitButton>
          </div>
        </form.Form>
      </form.AppForm>
    </Group>
  );
}

// ───────────────────────────── Question cards ─────────────────────────────

interface CardDraft {
  id: string;
  promptId: string;
  question: string;
  answer: string;
  /** An audience name or `circle:<id>`. */
  audience: string;
  hidden: boolean;
}

const cardDraftsOf = (cards: identity.ProfileQaCard[]): CardDraft[] =>
  cards.map((c) => ({
    id: c.id,
    promptId: c.promptId,
    question: c.promptId ? "" : (c.question?.ja ?? ""),
    answer: c.answer,
    audience: cardAudienceValue(c.audience),
    hidden: c.hidden,
  }));

function CardsGroup({ extras }: { extras: identity.ProfileExtras }) {
  const { t, i18n } = useTranslation(NS);
  const save = useSave();
  const { data: prompts } = useQuery({
    queryKey: ["identity", "profile-prompts"],
    queryFn: () => profileClient().listProfilePrompts({}),
    staleTime: Number.POSITIVE_INFINITY,
  });
  // The owner's own circles, for cards only some of them see (shared with the friends screens).
  const { data: circles } = useQuery({
    queryKey: ["social", "circles", "list"],
    queryFn: () => api().service(social.CircleService).listCircles({}),
  });
  /** The prompt chosen for the next card ("" for a question of one's own); not part of what is saved. */
  const [picking, setPicking] = useState("");
  const form = useAppForm({
    defaultValues: { cards: cardDraftsOf(extras.qaCards) },
    onSubmit: async ({ value, formApi }) => {
      try {
        const response = await save({
          qaCards: create(identity.ProfileQaCardListSchema, {
            items: value.cards.map((c) =>
              create(identity.ProfileQaCardInputSchema, {
                id: c.id,
                promptId: c.promptId,
                question: c.question,
                answer: c.answer,
                hidden: c.hidden,
                audience: cardAudienceRef(c.audience),
              }),
            ),
          }),
        });
        formApi.reset({ cards: cardDraftsOf(response.extras?.qaCards ?? []) });
      } catch (error) {
        refused(formApi, error);
      }
    },
  });
  const cards = useStore(form.store, (state) => state.values.cards);
  const promptText = (id: string) => {
    const prompt = prompts?.prompts.find((p) => p.id === id);
    if (!prompt) return id;
    return `${prompt.emoji} ${i18n.language.startsWith("en") ? prompt.question?.en : prompt.question?.ja}`;
  };
  const used = new Set(cards.map((c) => c.promptId));
  const available = (prompts?.prompts ?? []).filter((p) => !used.has(p.id));
  const audienceOptions = [
    ...AUDIENCES.map((name) => ({ value: name, label: t(`audience.${name}`) })),
    ...(circles?.circles ?? [])
      .filter((circle) => circle.kind !== social.CircleKind.CLOSE_FRIENDS)
      .map((circle) => ({
        value: `circle:${circle.id}`,
        label: t("audience.circle", { name: `${circle.emoji} ${circle.name}`.trim() }),
      })),
  ];

  return (
    <Group title={t("cards.title")} lead={t("cards.lead")}>
      <form.AppForm>
        <form.Form>
          <form.AppField name="cards" mode="array">
            {(list) => (
              <>
                <ul className="flex flex-col gap-4">
                  {cards.map((card, index) => (
                    <li
                      key={card.id || `new-${index}`}
                      className="rounded-2xl border-2 border-line p-3"
                      data-testid="card-editor"
                    >
                      <div className="flex items-center gap-2">
                        <p className="min-w-0 flex-1 truncate font-black">
                          {card.promptId ? promptText(card.promptId) : t("cards.free")}
                        </p>
                        <Button
                          size="icon-sm"
                          variant="ghost"
                          aria-label={t("cards.up")}
                          disabled={index === 0}
                          onClick={() => list.moveValue(index, index - 1)}
                        >
                          <ArrowUp className="size-4" />
                        </Button>
                        <Button
                          size="icon-sm"
                          variant="ghost"
                          aria-label={t("cards.down")}
                          disabled={index === cards.length - 1}
                          onClick={() => list.moveValue(index, index + 1)}
                        >
                          <ArrowDown className="size-4" />
                        </Button>
                        <Button
                          size="icon-sm"
                          variant="ghost"
                          aria-label={t("cards.delete")}
                          onClick={() => list.removeValue(index)}
                        >
                          <Trash2 className="size-4" />
                        </Button>
                      </div>
                      {!card.promptId && (
                        <form.AppField
                          name={`cards[${index}].question`}
                          validators={{ onChange: cardQuestionRule }}
                        >
                          {(field) => (
                            <field.TextField
                              namespace={NS}
                              className="mt-2"
                              label={t("cards.question")}
                              maxLength={CARD_QUESTION_MAX}
                            />
                          )}
                        </form.AppField>
                      )}
                      <form.AppField
                        name={`cards[${index}].answer`}
                        validators={{ onChange: cardAnswerRule }}
                      >
                        {(field) => (
                          <field.TextArea
                            namespace={NS}
                            className="mt-2"
                            label={t("cards.answer")}
                            rows={2}
                            maxLength={CARD_ANSWER_MAX}
                          />
                        )}
                      </form.AppField>
                      <div className="mt-2 grid gap-2 sm:grid-cols-2 sm:items-center">
                        <form.AppField name={`cards[${index}].audience`}>
                          {(field) => (
                            <field.Control>
                              {(audience: string, change) => (
                                <SelectField<string>
                                  label={t("whoSees")}
                                  value={audience}
                                  onChange={change}
                                  options={audienceOptions}
                                />
                              )}
                            </field.Control>
                          )}
                        </form.AppField>
                        <form.AppField name={`cards[${index}].hidden`}>
                          {(field) => (
                            <field.Control>
                              {(hidden: boolean, change) => (
                                <SwitchRow
                                  label={t("cards.hidden")}
                                  checked={hidden}
                                  onChange={change}
                                />
                              )}
                            </field.Control>
                          )}
                        </form.AppField>
                      </div>
                    </li>
                  ))}
                </ul>
                <div className="mt-4 flex flex-wrap items-end gap-2">
                  <SelectField<string>
                    className="min-w-56 flex-1"
                    label={t("cards.pick")}
                    value={picking}
                    onChange={setPicking}
                    options={[
                      { value: "", label: t("cards.freeOption") },
                      ...available.map((p) => ({ value: p.id, label: promptText(p.id) })),
                    ]}
                  />
                  <Button
                    variant="secondary"
                    icon={<Plus className="size-4" />}
                    disabled={cards.length >= MAX_CARDS}
                    onClick={() => {
                      list.pushValue({
                        id: "",
                        promptId: picking,
                        question: "",
                        answer: "",
                        audience: "PUBLIC",
                        hidden: false,
                      });
                      setPicking("");
                    }}
                  >
                    {t("cards.add")}
                  </Button>
                </div>
              </>
            )}
          </form.AppField>
          <div className="mt-4 flex justify-end">
            <form.SubmitButton>{t("save")}</form.SubmitButton>
          </div>
        </form.Form>
      </form.AppForm>
    </Group>
  );
}

// ───────────────────────────── 推し ─────────────────────────────

interface OshiDraft {
  id: string;
  name: string;
  url: string;
  emoji: string;
  imageUrl?: string;
  /** Set when a new picture was chosen ("" removes it). */
  imageAssetId?: string;
}

function OshiGroup({ extras }: { extras: identity.ProfileExtras }) {
  const { t } = useTranslation(NS);
  const save = useSave();
  /** The row whose picture is being uploaded. */
  const [uploading, setUploading] = useState<number | null>(null);
  const form = useAppForm({
    defaultValues: {
      audience: audienceOf(extras, "oshi"),
      oshi: extras.oshi.map(
        (o): OshiDraft => ({
          id: o.id,
          name: o.name,
          url: o.url,
          emoji: o.emoji,
          imageUrl: o.image?.url,
        }),
      ),
    },
    onSubmit: async ({ value, formApi }) => {
      try {
        await save({
          visibility: visibilityWith(extras, "oshi", value.audience),
          oshi: create(identity.OshiListSchema, {
            items: value.oshi.map((o) =>
              create(identity.OshiInputSchema, {
                id: o.id,
                name: o.name.trim(),
                url: o.url.trim(),
                emoji: o.emoji.trim(),
                imageAssetId: o.imageAssetId,
              }),
            ),
          }),
        });
      } catch (error) {
        refused(formApi, error);
      }
    },
  });
  const oshi = useStore(form.store, (state) => state.values.oshi);
  const pick = async (index: number, file: File | undefined) => {
    if (!file) return;
    setUploading(index);
    try {
      const asset = await uploadAndProcess(file, { purpose: media.AssetPurpose.AVATAR });
      form.setFieldValue(`oshi[${index}].imageAssetId`, asset.id);
      form.setFieldValue(`oshi[${index}].imageUrl`, asset.url);
    } catch (error) {
      toast.error(errorMessage(error, { namespace: NS }));
    } finally {
      setUploading(null);
    }
  };
  return (
    <Group title={t("oshi.title")} lead={t("oshi.lead")}>
      <form.AppForm>
        <form.Form>
          <form.AppField name="oshi" mode="array">
            {(list) => (
              <>
                <ul className="flex flex-col gap-3">
                  {oshi.map((o, index) => (
                    <li
                      key={o.id || `new-${index}`}
                      className="flex flex-wrap items-end gap-2 rounded-2xl border-2 border-line p-3"
                    >
                      <label className="pressable grid size-14 shrink-0 cursor-pointer place-items-center overflow-hidden rounded-xl border-2 border-ink bg-surface-2">
                        {o.imageUrl ? (
                          <img src={o.imageUrl} alt="" className="size-full object-cover" />
                        ) : uploading === index ? (
                          <RefreshCw className="size-5 animate-spin" />
                        ) : (
                          <ImagePlus className="size-5" aria-label={t("oshi.image")} />
                        )}
                        <input
                          type="file"
                          accept="image/*"
                          className="sr-only"
                          onChange={(e) => void pick(index, e.target.files?.[0])}
                        />
                      </label>
                      <form.AppField
                        name={`oshi[${index}].name`}
                        validators={{ onChange: oshiNameRule }}
                      >
                        {(field) => (
                          <field.TextField
                            namespace={NS}
                            className="min-w-40 flex-1"
                            label={t("oshi.name")}
                            maxLength={OSHI_NAME_MAX}
                          />
                        )}
                      </form.AppField>
                      <form.AppField
                        name={`oshi[${index}].emoji`}
                        validators={{ onChange: oshiEmojiRule }}
                      >
                        {(field) => (
                          <field.TextField
                            live
                            namespace={NS}
                            className="w-20"
                            label={t("oshi.emoji")}
                            maxLength={8}
                          />
                        )}
                      </form.AppField>
                      <form.AppField
                        name={`oshi[${index}].url`}
                        validators={{ onChange: oshiUrlRule }}
                      >
                        {(field) => (
                          <field.TextField
                            namespace={NS}
                            className="min-w-48 flex-1"
                            label={t("oshi.url")}
                            type="url"
                            placeholder="https://"
                          />
                        )}
                      </form.AppField>
                      <Button
                        size="icon-sm"
                        variant="ghost"
                        aria-label={t("oshi.delete")}
                        onClick={() => list.removeValue(index)}
                      >
                        <Trash2 className="size-4" />
                      </Button>
                    </li>
                  ))}
                </ul>
                <div className="mt-4 flex flex-wrap items-end gap-2">
                  <Button
                    variant="secondary"
                    icon={<Plus className="size-4" />}
                    disabled={oshi.length >= MAX_OSHI}
                    onClick={() => list.pushValue({ id: "", name: "", url: "", emoji: "" })}
                  >
                    {t("oshi.add")}
                  </Button>
                  <div className="ml-auto w-44">
                    <form.AppField name="audience">
                      {(field) => (
                        <field.Control>
                          {(audience: common.Visibility, change) => (
                            <AudienceControl value={audience} onChange={change} />
                          )}
                        </field.Control>
                      )}
                    </form.AppField>
                  </div>
                </div>
              </>
            )}
          </form.AppField>
          <div className="mt-4 flex justify-end">
            <form.SubmitButton>{t("save")}</form.SubmitButton>
          </div>
        </form.Form>
      </form.AppForm>
    </Group>
  );
}

/** The audience picker of a list part, for its form's `audience` field. */
function AudienceControl({
  value,
  onChange,
}: {
  value: common.Visibility;
  onChange(next: common.Visibility): void;
}) {
  const { t } = useTranslation(NS);
  return <AudienceSelect label={t("whoSees")} value={value} onChange={onChange} />;
}

// ───────────────────────────── Favourite things ─────────────────────────────

function TagsGroup({ extras }: { extras: identity.ProfileExtras }) {
  const { t } = useTranslation(NS);
  const save = useSave();
  const form = useAppForm({
    defaultValues: {
      audience: audienceOf(extras, "tags"),
      tags: extras.tags.map((tag) => ({ category: tag.category, name: tag.name })),
    },
    onSubmit: async ({ value, formApi }) => {
      try {
        await save({
          visibility: visibilityWith(extras, "tags", value.audience),
          tags: create(identity.ProfileTagListSchema, {
            items: value.tags.map((tag) => create(identity.ProfileTagSchema, tag)),
          }),
        });
      } catch (error) {
        refused(formApi, error);
      }
    },
  });
  const tags = useStore(form.store, (state) => state.values.tags);

  // Adding one is a form of its own: a category and a name, by the rule of a name.
  const adder = useAppForm({
    defaultValues: { category: "MUSIC" as Category, name: "" },
    onSubmit: ({ value, formApi }) => {
      add(value.category, value.name);
      formApi.setFieldValue("name", "");
      formApi.setFieldMeta("name", (meta) => ({ ...meta, isTouched: false, isBlurred: false }));
    },
  });
  const [category, name] = useStore(adder.store, (state) => [
    state.values.category,
    state.values.name,
  ]);
  const categoryValue = identity.ProfileTagCategory[category];
  const { data: suggestions } = useQuery({
    queryKey: ["identity", "tag-suggestions", category, name.trim()],
    queryFn: () =>
      profileClient().suggestProfileTags({ category: categoryValue, query: name.trim() }),
    staleTime: 60_000,
  });
  function add(of: Category, typed: string) {
    const tag = { category: identity.ProfileTagCategory[of], name: typed.trim() };
    if (tags.some((other) => other.category === tag.category && other.name === tag.name)) return;
    form.pushFieldValue("tags", tag);
  }

  return (
    <Group title={t("tags.title")} lead={t("tags.lead")}>
      <ul className="flex flex-wrap gap-2" aria-label={t("tags.title")}>
        {tags.map((tag, index) => (
          <li key={`${tag.category}-${tag.name}`}>
            <Chip className="gap-1">
              <span className="text-ink-soft">
                {t(`category.${identity.ProfileTagCategory[tag.category]}`)}
              </span>
              {tag.name}
              <button
                type="button"
                aria-label={t("tags.remove", { name: tag.name })}
                onClick={() => form.removeFieldValue("tags", index)}
                className="ml-1 text-ink-faint hover:text-danger"
              >
                ×
              </button>
            </Chip>
          </li>
        ))}
      </ul>
      <adder.AppForm>
        <adder.Form className="mt-4 flex flex-wrap items-end gap-2">
          <adder.AppField name="category">
            {(field) => (
              <field.Control>
                {(value: Category, change) => (
                  <SelectField<Category>
                    className="w-40"
                    label={t("tags.category")}
                    value={value}
                    onChange={change}
                    options={CATEGORIES.map((c) => ({ value: c, label: t(`category.${c}`) }))}
                  />
                )}
              </field.Control>
            )}
          </adder.AppField>
          <adder.AppField name="name" validators={{ onChange: tagNameRule }}>
            {(field) => (
              <field.TextField
                namespace={NS}
                className="min-w-40 flex-1"
                label={t("tags.name")}
                maxLength={TAG_NAME_MAX}
              />
            )}
          </adder.AppField>
          <Button type="submit" variant="secondary" disabled={tags.length >= MAX_TAGS}>
            {t("tags.add")}
          </Button>
        </adder.Form>
      </adder.AppForm>
      {(suggestions?.suggestions.length ?? 0) > 0 && (
        <div className="mt-3">
          <p className="px-1 text-xs font-bold text-ink-faint">{t("tags.suggestions")}</p>
          <div className="mt-1 flex flex-wrap gap-1.5">
            {suggestions?.suggestions.slice(0, 10).map((s) => (
              <button
                key={s.name}
                type="button"
                onClick={() => add(category, s.name)}
                className="pressable rounded-full border-2 border-line px-3 py-1 text-sm font-bold"
              >
                {s.name} <span className="text-ink-faint">{s.count}</span>
              </button>
            ))}
          </div>
        </div>
      )}
      <form.AppForm>
        <form.Form className="mt-4 flex items-end justify-between gap-2">
          <div className="w-44">
            <form.AppField name="audience">
              {(field) => (
                <field.Control>
                  {(audience: common.Visibility, change) => (
                    <AudienceControl value={audience} onChange={change} />
                  )}
                </field.Control>
              )}
            </form.AppField>
          </div>
          <form.SubmitButton>{t("save")}</form.SubmitButton>
        </form.Form>
      </form.AppForm>
    </Group>
  );
}

// ───────────────────────────── Links ─────────────────────────────

function LinksGroup({ extras }: { extras: identity.ProfileExtras }) {
  const { t } = useTranslation(NS);
  const save = useSave();
  const me = useMe();
  const recheck = useMutation({
    mutationFn: () => accountClient().recheckProfileLinks({}),
    onSuccess: () => toast.success(t("links.rechecking")),
    onError: (error) => toast.error(errorMessage(error, { namespace: NS })),
  });
  const form = useAppForm({
    defaultValues: {
      audience: audienceOf(extras, "links"),
      links: extras.links.map((l) => ({ title: l.title, url: l.url })),
    },
    onSubmit: async ({ value, formApi }) => {
      try {
        await save({
          visibility: visibilityWith(extras, "links", value.audience),
          links: create(identity.ProfileLinkListSchema, {
            // A row left empty is dropped.
            items: value.links
              .filter((l) => l.url.trim() || l.title.trim())
              .map((l) =>
                create(identity.ProfileLinkInputSchema, {
                  title: l.title.trim(),
                  url: l.url.trim(),
                }),
              ),
          }),
        });
      } catch (error) {
        refused(formApi, error);
      }
    },
  });
  const links = useStore(form.store, (state) => state.values.links);
  const verified = (url: string) => extras.links.find((l) => l.url === url)?.verified ?? false;
  const profileUrl = `${window.location.origin}/u/${me?.user?.handle ?? ""}`;
  return (
    <Group title={t("links.title")} lead={t("links.lead", { url: profileUrl })}>
      <form.AppForm>
        <form.Form>
          <form.AppField name="links" mode="array">
            {(list) => (
              <>
                <ul className="flex flex-col gap-3">
                  {links.map((link, index) => (
                    <li key={`link-${index}`} className="flex flex-wrap items-end gap-2">
                      <form.AppField
                        name={`links[${index}].title`}
                        validators={{ onChange: linkTitleRule }}
                      >
                        {(field) => (
                          <field.TextField
                            live
                            namespace={NS}
                            className="w-40"
                            label={t("links.linkTitle")}
                            maxLength={LINK_TITLE_MAX}
                          />
                        )}
                      </form.AppField>
                      <form.AppField
                        name={`links[${index}].url`}
                        validators={{
                          // A row left empty is dropped rather than refused.
                          onChangeListenTo: [`links[${index}].title`],
                          onChange: ({ value, fieldApi }) => {
                            const title = fieldApi.form.getFieldValue(`links[${index}].title`);
                            if (!value.trim() && !title.trim()) return undefined;
                            return reasonOf(linkUrlRule, value);
                          },
                        }}
                      >
                        {(field) => (
                          <field.TextField
                            namespace={NS}
                            className="min-w-48 flex-1"
                            label={t("links.url")}
                            type="url"
                            placeholder="https://"
                          />
                        )}
                      </form.AppField>
                      {verified(link.url) && (
                        <BadgeCheck
                          className="mb-3 size-5 text-success"
                          aria-label={t("links.verified")}
                        />
                      )}
                      <Button
                        size="icon-sm"
                        variant="ghost"
                        aria-label={t("links.delete")}
                        onClick={() => list.removeValue(index)}
                      >
                        <Trash2 className="size-4" />
                      </Button>
                    </li>
                  ))}
                </ul>
                <div className="mt-4 flex flex-wrap items-end gap-2">
                  <Button
                    variant="secondary"
                    icon={<Plus className="size-4" />}
                    disabled={links.length >= MAX_LINKS}
                    onClick={() => list.pushValue({ title: "", url: "" })}
                  >
                    {t("links.add")}
                  </Button>
                  <Button
                    variant="ghost"
                    icon={<RefreshCw className="size-4" />}
                    loading={recheck.isPending}
                    onClick={() => recheck.mutate()}
                  >
                    {t("links.recheck")}
                  </Button>
                  <div className="ml-auto w-44">
                    <form.AppField name="audience">
                      {(field) => (
                        <field.Control>
                          {(audience: common.Visibility, change) => (
                            <AudienceControl value={audience} onChange={change} />
                          )}
                        </field.Control>
                      )}
                    </form.AppField>
                  </div>
                </div>
              </>
            )}
          </form.AppField>
          <div className="mt-4 flex justify-end">
            <form.SubmitButton>{t("save")}</form.SubmitButton>
          </div>
        </form.Form>
      </form.AppForm>
    </Group>
  );
}

// ───────────────────────────── The pinned song ─────────────────────────────

function SongGroup({ extras }: { extras: identity.ProfileExtras }) {
  const { t } = useTranslation(NS);
  const me = useMe();
  const pin = async (request: { track?: string; clear?: boolean }) => {
    try {
      await accountClient().pinSong(request);
      const fresh = await accountClient().getMe({});
      if (fresh.me) adoptMe(fresh.me);
      toast.success(t("saved"));
      return true;
    } catch (error) {
      toast.error(errorMessage(error, { namespace: NS }));
      return false;
    }
  };
  // Empty pins what is playing now; a Spotify link pins that track (the server reads either).
  const form = useAppForm({
    defaultValues: { track: "" },
    onSubmit: async ({ value, formApi }) => {
      if (await pin({ track: value.track })) formApi.reset();
    },
  });
  const track = useStore(form.store, (state) => state.values.track);
  const song = extras.pinnedSong;
  return (
    <Group title={t("song.title")} lead={t("song.lead")}>
      {song?.title ? (
        <div className="flex items-center gap-3">
          {song.artworkUrl ? (
            <img src={song.artworkUrl} alt="" className="size-14 rounded-xl object-cover" />
          ) : (
            <span className="grid size-14 place-items-center rounded-xl bg-mint text-[#17122b]">
              <Music className="size-6" />
            </span>
          )}
          <span className="min-w-0 flex-1">
            <span className="block truncate font-black">{song.title}</span>
            <span className="block truncate text-sm text-ink-soft">{song.artist}</span>
          </span>
          <Button
            variant="ghost"
            icon={<EyeOff className="size-4" />}
            onClick={() => void pin({ clear: true })}
          >
            {t("song.clear")}
          </Button>
        </div>
      ) : (
        <p className="text-sm text-ink-soft">{t("song.none")}</p>
      )}
      <form.AppForm>
        <form.Form className="mt-4 flex flex-wrap items-end gap-2">
          <form.AppField name="track">
            {(field) => (
              <field.TextField
                className="min-w-56 flex-1"
                label={t("song.track")}
                placeholder="https://open.spotify.com/track/…"
              />
            )}
          </form.AppField>
          <form.SubmitButton disabled={!me}>
            {track.trim() ? t("song.pin") : t("song.pinNow")}
          </form.SubmitButton>
        </form.Form>
      </form.AppForm>
    </Group>
  );
}
