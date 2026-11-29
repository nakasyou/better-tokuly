import { useInfiniteQuery } from "@tanstack/react-query";
import { miniAppQueries } from "@tokuly/core/miniapps";
import { Search } from "lucide-react";
import { useState } from "react";
import { useDebounce } from "use-debounce";
import { Dialog } from "#/components/ui/dialog";
import { LoadMore } from "#/components/ui/load-more";
import { Spinner } from "#/components/ui/spinner";
import { EmojiText } from "#/features/emoji";
import { useTranslation } from "#/lib/use-translation";
import { type dev, miniAppClient, NS } from "./api";
import { AppIcon } from "./parts";

/**
 * The store as a chat's picker: approved mini apps, newest first, searched by
 * name. Picking one hands it to `onPick` (the chat sends its card).
 */
export function MiniAppPicker({
  open,
  onOpenChange,
  onPick,
}: {
  open: boolean;
  onOpenChange(open: boolean): void;
  onPick(miniApp: dev.MiniApp): void;
}) {
  const { t } = useTranslation(NS);
  const [text, setText] = useState("");
  const [query] = useDebounce(text.trim(), 300);
  return (
    <Dialog
      open={open}
      onOpenChange={(next) => {
        if (!next) setText("");
        onOpenChange(next);
      }}
      title={t("store.title")}
      description={t("store.lead")}
      className="sm:h-[min(40rem,calc(100dvh-4rem))]"
    >
      <label className="flex h-11 items-center gap-2 rounded-full border-2 border-line bg-surface px-4 focus-within:border-brand">
        <Search className="size-4 text-ink-faint" />
        <input
          value={text}
          onChange={(event) => setText(event.target.value)}
          maxLength={50}
          placeholder={t("store.search")}
          aria-label={t("store.search")}
          className="min-w-0 flex-1 bg-transparent font-medium outline-none"
          data-testid="mini-app-search"
        />
      </label>
      {open && <Results query={query} onPick={onPick} />}
    </Dialog>
  );
}

function Results({ query, onPick }: { query: string; onPick(miniApp: dev.MiniApp): void }) {
  const { t } = useTranslation(NS);
  const results = useInfiniteQuery(miniAppQueries.store(miniAppClient, query));
  const miniApps = results.data?.pages.flatMap((page) => page.miniApps) ?? [];
  if (results.isPending) return <Spinner className="mx-auto my-8" />;
  if (results.isError)
    return <p className="py-8 text-center text-sm text-danger">{t("store.failed")}</p>;
  if (miniApps.length === 0)
    return (
      <p className="py-8 text-center text-sm font-bold text-ink-soft">
        {query ? t("store.noMatch") : t("store.empty")}
      </p>
    );
  return (
    <ul className="mt-3 flex flex-col gap-1" data-testid="mini-app-store">
      {miniApps.map((miniApp) => (
        <li key={miniApp.appId}>
          <button
            type="button"
            onClick={() => onPick(miniApp)}
            className="flex w-full items-center gap-3 rounded-2xl p-2 text-left hover:bg-surface-2"
            data-testid="mini-app-store-item"
          >
            <AppIcon icon={miniApp.icon} name={miniApp.name} />
            <span className="min-w-0 flex-1">
              <span className="block truncate font-black">
                <EmojiText text={miniApp.name} />
              </span>
              <span className="block truncate text-xs text-ink-soft">
                {t("byline", { handle: miniApp.developer?.handle ?? "" })}
              </span>
            </span>
          </button>
        </li>
      ))}
      <LoadMore query={results} />
    </ul>
  );
}
