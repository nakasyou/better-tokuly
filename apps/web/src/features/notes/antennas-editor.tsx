import { useStore } from "@tanstack/react-form";
import { useQueryClient } from "@tanstack/react-query";
import { useNavigate } from "@tanstack/react-router";
import { type common, notes } from "@tokuly/api";
import { charCount, listKeys, notesKeys } from "@tokuly/core/notes";
import { Plus, X } from "lucide-react";
import { useId, useState } from "react";
import { toast } from "sonner";
import { useDebounce } from "use-debounce";
import { Avatar } from "#/components/ui/avatar";
import { Button } from "#/components/ui/button";
import { Dialog } from "#/components/ui/dialog";
import { TextField } from "#/components/ui/field";
import { reasonOf, refuseFields, useAppForm } from "#/components/ui/form";
import { ListRow } from "#/components/ui/page";
import { SwitchRow } from "#/components/ui/switch";
import { cn } from "#/lib/cn";
import { useTranslation } from "#/lib/use-translation";
import {
  ANTENNA_NAME_MAX,
  ANTENNA_USERS_MAX,
  antennaNameRule,
  antennaUsersRule,
  EXCLUDE_WORDS_MAX,
  excludeWordsRule,
  KEYWORD_GROUPS_MAX,
  keywordGroupRule,
  keywordGroupsOf,
  splitWords,
} from "./antenna-rules";
import { antennaClient, useLists, useUserSearch } from "./lists-api";
import { LISTS_NS } from "./lists-editor";

export const SOURCES = [
  { value: notes.AntennaSource.EVERYONE, key: "everyone" },
  { value: notes.AntennaSource.FOLLOWING, key: "following" },
  { value: notes.AntennaSource.LIST, key: "list" },
  { value: notes.AntennaSource.USERS, key: "users" },
] as const;

export function sourceKey(source: notes.AntennaSource): (typeof SOURCES)[number]["key"] {
  return SOURCES.find((item) => item.value === source)?.key ?? "everyone";
}

/** Creating an antenna (`antenna` absent) or changing one. */
export function AntennaEditor({
  open,
  onOpenChange,
  antenna,
}: {
  open: boolean;
  onOpenChange(open: boolean): void;
  antenna?: notes.Antenna;
}) {
  const { t } = useTranslation("notelists");
  return (
    <Dialog
      open={open}
      onOpenChange={onOpenChange}
      title={antenna ? t("antennaEditor.editTitle") : t("antennaEditor.createTitle")}
    >
      {open && <AntennaForm antenna={antenna} onDone={() => onOpenChange(false)} />}
    </Dialog>
  );
}

function AntennaForm({ antenna, onDone }: { antenna?: notes.Antenna; onDone(): void }) {
  const { t } = useTranslation("notelists");
  const queryClient = useQueryClient();
  const navigate = useNavigate();
  const radioName = useId();
  const lists = useLists();

  const form = useAppForm({
    defaultValues: {
      name: antenna?.name ?? "",
      groups: antenna?.keywords.length
        ? antenna.keywords.map((group) => group.words.join(" "))
        : [""],
      exclude: antenna?.excludeWords.join(" ") ?? "",
      source: antenna?.source || notes.AntennaSource.EVERYONE,
      listId: antenna?.listId ?? "",
      users: antenna?.users ?? ([] as common.UserSummary[]),
      withReplies: antenna?.withReplies ?? false,
      mediaOnly: antenna?.mediaOnly ?? false,
      notify: antenna?.notify ?? false,
    },
    onSubmit: async ({ value, formApi }) => {
      const input = {
        name: value.name,
        keywords: keywordGroupsOf(value.groups).map((words) => ({ words })),
        excludeWords: splitWords(value.exclude),
        source: value.source,
        listId: value.source === notes.AntennaSource.LIST ? value.listId : "",
        userIds:
          value.source === notes.AntennaSource.USERS ? value.users.map((user) => user.id) : [],
        withReplies: value.withReplies,
        mediaOnly: value.mediaOnly,
        notify: value.notify,
      };
      try {
        const saved = antenna
          ? (await antennaClient().updateAntenna({ antennaId: antenna.id, antenna: input })).antenna
          : (await antennaClient().createAntenna({ antenna: input })).antenna;
        if (saved) queryClient.setQueryData(listKeys.antenna(saved.id), saved);
        await queryClient.invalidateQueries({ queryKey: listKeys.antennas, exact: true });
        toast.success(antenna ? t("toast.antennaSaved") : t("toast.antennaCreated"));
        onDone();
        if (!antenna && saved)
          void navigate({ to: "/notes/antennas/$antennaId", params: { antennaId: saved.id } });
        if (antenna)
          await queryClient.resetQueries({
            queryKey: notesKeys.timeline({ kind: "antenna", antennaId: antenna.id }),
          });
      } catch (error) {
        const text = refuseFields(formApi, error, FIELD_OF_REASON, LISTS_NS.namespace);
        if (text) toast.error(text);
      }
    },
  });
  const [name, source, groups] = useStore(form.store, (state) => [
    state.values.name,
    state.values.source,
    state.values.groups,
  ]);

  return (
    <form.AppForm>
      <form.Form className="flex flex-col gap-4">
        <form.AppField name="name" validators={{ onChange: antennaNameRule }}>
          {(field) => (
            <field.TextField
              live
              namespace={LISTS_NS.namespace}
              label={t("antennaEditor.name")}
              placeholder={t("antennaEditor.namePlaceholder")}
              hint={`${charCount(name.trim())}/${ANTENNA_NAME_MAX}`}
              autoFocus
            />
          )}
        </form.AppField>

        <form.AppField name="source">
          {(field) => (
            <fieldset className="flex flex-col gap-1.5">
              <legend className="mb-1.5 px-1 text-sm font-bold text-ink-soft">
                {t("antennaEditor.source")}
              </legend>
              <div className="grid grid-cols-2 gap-2">
                {SOURCES.map((item) => (
                  <label
                    key={item.key}
                    className={cn(
                      "flex cursor-pointer items-center gap-2 rounded-2xl border-2 px-3 py-2.5 text-sm font-bold",
                      source === item.value ? "border-brand bg-surface-2" : "border-line",
                    )}
                  >
                    <input
                      type="radio"
                      name={radioName}
                      className="accent-[var(--color-brand)]"
                      checked={source === item.value}
                      onChange={() => field.handleChange(item.value)}
                    />
                    {t(`antennas.source.${item.key}`)}
                  </label>
                ))}
              </div>
            </fieldset>
          )}
        </form.AppField>

        {source === notes.AntennaSource.LIST && (
          <form.AppField
            name="listId"
            validators={{
              onChange: ({ value }) => (value ? undefined : t("antennaEditor.needList")),
            }}
          >
            {(field) => (
              <fieldset className="flex flex-col gap-1">
                <legend className="mb-1.5 px-1 text-sm font-bold text-ink-soft">
                  {t("antennaEditor.chooseList")}
                </legend>
                <field.Control>
                  {(listId: string, change) =>
                    (lists.data ?? []).map((list) => (
                      <label
                        key={list.id}
                        className="flex cursor-pointer items-center gap-2 rounded-2xl px-3 py-2 font-bold hover:bg-surface-2"
                      >
                        <input
                          type="radio"
                          name={`${radioName}-list`}
                          checked={listId === list.id}
                          onChange={() => change(list.id)}
                        />
                        {list.name}
                      </label>
                    ))
                  }
                </field.Control>
                <field.Errors />
              </fieldset>
            )}
          </form.AppField>
        )}

        {source === notes.AntennaSource.USERS && (
          <form.AppField
            name="users"
            validators={{ onChange: ({ value }) => reasonOf(antennaUsersRule, value) }}
          >
            {(field) => (
              <div className="flex flex-col gap-1.5">
                <field.Control>
                  {(users: common.UserSummary[], change) => (
                    <UsersPicker users={users} onChange={change} />
                  )}
                </field.Control>
                <field.Errors namespace={LISTS_NS.namespace} />
              </div>
            )}
          </form.AppField>
        )}

        <form.AppField
          name="groups"
          mode="array"
          validators={{
            // Notes from everyone or from those followed are narrowed by keywords; a list or chosen
            // accounts narrow them already.
            onChangeListenTo: ["source"],
            onChange: ({ value, fieldApi }) =>
              NEEDS_KEYWORDS.has(fieldApi.form.getFieldValue("source")) &&
              keywordGroupsOf(value).length === 0
                ? t("antennaEditor.needKeyword")
                : undefined,
          }}
        >
          {(list) => (
            <div className="flex flex-col gap-2">
              <p className="px-1 text-sm font-bold text-ink-soft">{t("antennaEditor.keywords")}</p>
              <p className="px-1 text-xs text-ink-faint">{t("antennaEditor.keywordsHint")}</p>
              {groups.map((_, index) => (
                <div key={index} className="flex items-start gap-2">
                  <form.AppField
                    name={`groups[${index}]`}
                    validators={{ onChange: keywordGroupRule }}
                  >
                    {(field) => (
                      <field.TextField
                        live
                        namespace={LISTS_NS.namespace}
                        className="flex-1"
                        label={t("antennaEditor.group", { index: index + 1 })}
                        placeholder={t("antennaEditor.groupPlaceholder")}
                      />
                    )}
                  </form.AppField>
                  {groups.length > 1 && (
                    <Button
                      type="button"
                      size="icon"
                      variant="ghost"
                      className="mt-7"
                      aria-label={t("antennaEditor.removeGroup", { index: index + 1 })}
                      onClick={() => list.removeValue(index)}
                    >
                      <X className="size-4" />
                    </Button>
                  )}
                </div>
              ))}
              {groups.length < KEYWORD_GROUPS_MAX && (
                <Button
                  type="button"
                  variant="ghost"
                  size="sm"
                  className="self-start"
                  icon={<Plus className="size-4" />}
                  onClick={() => list.pushValue("")}
                >
                  {t("antennaEditor.addGroup")}
                </Button>
              )}
              <list.Errors />
            </div>
          )}
        </form.AppField>

        <form.AppField name="exclude" validators={{ onChange: excludeWordsRule }}>
          {(field) => (
            <field.TextField
              live
              namespace={LISTS_NS.namespace}
              label={t("antennaEditor.exclude")}
              placeholder={t("antennaEditor.excludePlaceholder")}
              hint={t("antennaEditor.excludeHint", { max: EXCLUDE_WORDS_MAX })}
            />
          )}
        </form.AppField>

        <div className="flex flex-col">
          {(
            [
              ["withReplies", "antennaEditor.withReplies"],
              ["mediaOnly", "antennaEditor.mediaOnly"],
              ["notify", "antennaEditor.notify"],
            ] as const
          ).map(([name, label]) => (
            <form.AppField key={name} name={name}>
              {(field) => (
                <field.Control>
                  {(checked: boolean, change) => (
                    <SwitchRow label={t(label)} checked={checked} onChange={change} />
                  )}
                </field.Control>
              )}
            </form.AppField>
          ))}
        </div>

        <form.SubmitButton block>
          {antenna ? t("antennaEditor.save") : t("antennaEditor.create")}
        </form.SubmitButton>
      </form.Form>
    </form.AppForm>
  );
}

/** The sources whose notes only keywords narrow down. */
const NEEDS_KEYWORDS = new Set([notes.AntennaSource.EVERYONE, notes.AntennaSource.FOLLOWING]);

/** Which field a refusal of the server belongs under. */
const FIELD_OF_REASON = {
  INVALID_NAME: "name",
  INVALID_USERS: "users",
  LIST_NOT_FOUND: "listId",
} as const;

/** The accounts of a USERS antenna: chips of the chosen ones, and a search to add more. */
function UsersPicker({
  users,
  onChange,
}: {
  users: common.UserSummary[];
  onChange(users: common.UserSummary[]): void;
}) {
  const { t } = useTranslation("notelists");
  const [text, setText] = useState("");
  const [query] = useDebounce(text.trim(), 300);
  const results = useUserSearch(query);
  const chosen = new Set(users.map((user) => user.id));
  return (
    <div className="flex flex-col gap-2">
      <p className="px-1 text-sm font-bold text-ink-soft">
        {t("antennaEditor.users")} ·{" "}
        {t("antennaEditor.usersHint", { count: users.length, max: ANTENNA_USERS_MAX })}
      </p>
      {users.length > 0 && (
        <div className="flex flex-wrap gap-1.5">
          {users.map((user) => (
            <span
              key={user.id}
              className="inline-flex items-center gap-1.5 rounded-full bg-surface-2 py-1 pr-1 pl-1.5 text-sm font-bold"
            >
              <Avatar user={user} size="xs" />
              {user.displayName || `@${user.handle}`}
              <button
                type="button"
                aria-label={`${t("list.removeMember", { name: user.displayName || user.handle })}`}
                className="grid size-6 place-items-center rounded-full hover:bg-surface-3"
                onClick={() => onChange(users.filter((item) => item.id !== user.id))}
              >
                <X className="size-3.5" />
              </button>
            </span>
          ))}
        </div>
      )}
      <TextField
        aria-label={t("add.search")}
        placeholder={t("add.search")}
        value={text}
        onChange={(event) => setText(event.target.value)}
      />
      {(results.data ?? [])
        .filter((result) => result.user && !chosen.has(result.user.id))
        .slice(0, 5)
        .map((result) => (
          <ListRow
            key={result.user!.id}
            leading={<Avatar user={result.user} size="sm" />}
            title={result.user!.displayName || `@${result.user!.handle}`}
            subtitle={`@${result.user!.handle}`}
            trailing={
              <Button
                type="button"
                size="sm"
                disabled={users.length >= ANTENNA_USERS_MAX}
                onClick={() => {
                  onChange([...users, result.user!]);
                  setText("");
                }}
              >
                {t("add.add")}
              </Button>
            }
          />
        ))}
    </div>
  );
}
