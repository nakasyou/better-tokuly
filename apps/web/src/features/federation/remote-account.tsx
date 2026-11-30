import { useMutation, useQueryClient } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import { common, federation } from "@tokuly/api";
import { followStateText, hostOfAddress } from "@tokuly/core/federation";
import { Bot, ExternalLink, EyeOff, Globe } from "lucide-react";
import { Fragment, useState } from "react";
import { toast } from "sonner";
import { Button } from "#/components/ui/button";
import { ConfirmDialog } from "#/components/ui/confirm";
import { ReportDialog } from "#/features/engagement";
import { errorMessage } from "#/lib/errors";
import { useTranslation } from "#/lib/use-translation";
import { federationClient, federationKeys } from "./data";
import { RemoteEmojiText } from "./remote-emoji-text";

/** The first letter of an account elsewhere, where a picture would be (none is fetched). */
export function RemoteInitial({
  account,
  large,
}: {
  account: { displayName: string; address: string; avatar?: { url: string } };
  large?: boolean;
}) {
  const size = large ? "size-16" : "size-10";
  const [failed, setFailed] = useState(false);
  // Served by this server (the image proxy), never loaded from the other one.
  if (account.avatar?.url && !failed)
    return (
      <img
        src={account.avatar.url}
        alt=""
        onError={() => setFailed(true)}
        className={`${size} shrink-0 rounded-full bg-surface-2 object-cover`}
      />
    );
  const letter = (account.displayName || account.address.replace(/^@/, ""))
    .slice(0, 1)
    .toUpperCase();
  return (
    <span
      aria-hidden
      className={
        large
          ? "grid size-16 shrink-0 place-items-center rounded-full bg-sky text-2xl font-black text-[#17122b]"
          : "grid size-10 shrink-0 place-items-center rounded-full bg-sky font-black text-[#17122b]"
      }
    >
      {letter}
    </span>
  );
}

/** Follow, unfollow, block and unblock an account elsewhere; the cache follows each answer. */
function useAccountActions(account: federation.RemoteAccount) {
  const { t } = useTranslation("federation");
  const queryClient = useQueryClient();
  const settle = (next: Partial<federation.RemoteAccount>) => {
    // Both the lookup by address and by actor URL show the same account.
    for (const key of [
      federationKeys.account(account.address),
      federationKeys.account(account.actorUrl),
    ]) {
      queryClient.setQueryData(key, (old: federation.LookUpRemoteAccountResponse | undefined) =>
        old?.account ? { ...old, account: { ...old.account, ...next } } : old,
      );
    }
    return Promise.all([
      queryClient.invalidateQueries({ queryKey: federationKeys.following }),
      queryClient.invalidateQueries({ queryKey: federationKeys.followers }),
      queryClient.invalidateQueries({ queryKey: federationKeys.settings }),
      queryClient.invalidateQueries({ queryKey: federationKeys.hiddenServers }),
    ]);
  };
  const host = hostOfAddress(account.address);
  const failed = (error: unknown) => toast.error(errorMessage(error, { namespace: "federation" }));
  const actorUrl = account.actorUrl;
  return {
    follow: useMutation({
      mutationFn: () => federationClient().followRemoteAccount({ actorUrl }),
      onSuccess: (response) => {
        toast.success(t("account.followed"));
        return settle({ followState: response.account?.followState });
      },
      onError: failed,
    }),
    unfollow: useMutation({
      mutationFn: () => federationClient().unfollowRemoteAccount({ actorUrl }),
      onSuccess: () => {
        toast.success(t("account.unfollowed"));
        return settle({ followState: federation.RemoteFollowState.UNSPECIFIED });
      },
      onError: failed,
    }),
    block: useMutation({
      mutationFn: () => federationClient().blockRemoteAccount({ actorUrl }),
      onSuccess: () => {
        toast.success(t("account.blockedToast"));
        return settle({ blocked: true, followState: federation.RemoteFollowState.UNSPECIFIED });
      },
      onError: failed,
    }),
    hideServer: useMutation({
      mutationFn: async (hidden: boolean) => {
        if (hidden) await federationClient().hideRemoteServer({ host });
        else await federationClient().unhideRemoteServer({ host });
      },
      onSuccess: (_, hidden) => {
        toast.success(t(hidden ? "servers.hidden" : "servers.shown", { host }));
        return settle({ serverHidden: hidden });
      },
      onError: failed,
    }),
    unblock: useMutation({
      mutationFn: () => federationClient().unblockRemoteAccount({ actorUrl }),
      onSuccess: () => {
        toast.success(t("account.unblockedToast"));
        return settle({ blocked: false });
      },
      onError: failed,
    }),
  };
}

/**
 * An account on another server: its name, address and profile text as
 * plain text, a link to its own page, and the caller's follow and block.
 * `compact`: a row of a list, the name linking to the full profile.
 */
export function RemoteAccountCard({
  account,
  compact,
}: {
  account: federation.RemoteAccount;
  compact?: boolean;
}) {
  const { t } = useTranslation("federation");
  const actions = useAccountActions(account);
  const [confirmBlock, setConfirmBlock] = useState(false);
  const [confirmHide, setConfirmHide] = useState(false);
  const [reporting, setReporting] = useState(false);
  const state = account.followState;
  const following = state !== federation.RemoteFollowState.UNSPECIFIED;
  const busy = Object.values(actions).some((action) => action.isPending);

  const followButton = account.blocked ? (
    <Button variant="secondary" size="sm" disabled={busy} onClick={() => actions.unblock.mutate()}>
      {t("account.unblock")}
    </Button>
  ) : following ? (
    <Button
      variant="secondary"
      size="sm"
      disabled={busy}
      onClick={() => actions.unfollow.mutate()}
      title={t("account.unfollow")}
    >
      {t(followStateText(state))}
    </Button>
  ) : (
    <Button size="sm" disabled={busy} onClick={() => actions.follow.mutate()}>
      {t("account.follow")}
    </Button>
  );

  const name = (
    <span className="block truncate font-black">
      <RemoteEmojiText text={account.displayName || account.address} emojis={account.emojis} />
      {account.bot && (
        <span className="ml-1.5 inline-flex items-center gap-0.5 align-middle text-xs font-bold text-ink-soft">
          <Bot className="size-3.5" aria-hidden />
          {t("account.bot")}
        </span>
      )}
    </span>
  );

  if (compact) {
    return (
      <div className="flex items-center gap-3 rounded-2xl px-3 py-2" data-testid="remote-account">
        <RemoteInitial account={account} />
        <Link
          to="/fediverse/$address"
          params={{ address: account.address }}
          className="min-w-0 flex-1 hover:underline"
        >
          {name}
          <span className="block truncate text-sm text-ink-soft">{account.address}</span>
        </Link>
        {followButton}
      </div>
    );
  }

  return (
    <div className="flex flex-col gap-3" data-testid="remote-account">
      {account.header?.url && (
        // Served by this server (the image proxy), like the avatar.
        <img
          src={account.header.url}
          alt=""
          className="h-28 w-full rounded-2xl bg-surface-2 object-cover sm:h-36"
        />
      )}
      <div className="flex items-center gap-3">
        <RemoteInitial account={account} large />
        <div className="min-w-0 flex-1">
          {name}
          <span className="flex items-center gap-1 truncate text-sm text-ink-soft">
            <Globe className="size-3.5 shrink-0" aria-hidden />
            {account.address}
          </span>
        </div>
      </div>
      {account.summary && (
        <p className="text-sm leading-relaxed whitespace-pre-line">
          <RemoteEmojiText text={account.summary} emojis={account.emojis} />
        </p>
      )}
      {account.fields.length > 0 && (
        <dl
          data-testid="remote-fields"
          className="grid grid-cols-[auto_minmax(0,1fr)] gap-x-3 gap-y-1.5 rounded-2xl bg-surface-2 px-3 py-2.5 text-sm"
        >
          {account.fields.map((field, index) => (
            <Fragment key={`${field.name}-${index}`}>
              <dt className="font-bold text-ink-soft">
                <RemoteEmojiText text={field.name} emojis={account.emojis} />
              </dt>
              <dd className="min-w-0 break-words">
                <RemoteEmojiText text={field.value} emojis={account.emojis} />
              </dd>
            </Fragment>
          ))}
        </dl>
      )}
      <div className="flex flex-wrap items-center gap-2">
        {followButton}
        {!account.blocked && (
          <Button variant="ghost" size="sm" disabled={busy} onClick={() => setConfirmBlock(true)}>
            {t("account.block")}
          </Button>
        )}
        {account.blocked && (
          <span className="text-sm font-bold text-danger">{t("account.blocked")}</span>
        )}
        {account.id && (
          <Button variant="ghost" size="sm" onClick={() => setReporting(true)}>
            {t("account.report")}
          </Button>
        )}
        <span className="flex-1" />
        {account.profileUrl && (
          <a
            href={account.profileUrl}
            target="_blank"
            rel="noopener noreferrer nofollow"
            className="inline-flex items-center gap-1 text-sm font-bold text-brand hover:underline"
          >
            {t("account.openOnServer")}
            <ExternalLink className="size-3.5" aria-hidden />
          </a>
        )}
      </div>
      {!account.blocked && <p className="text-xs text-ink-soft">{t("account.postsHint")}</p>}
      <div className="flex flex-wrap items-center gap-2 border-t-2 border-line pt-3">
        {account.serverHidden && (
          <span className="inline-flex items-center gap-1 text-sm font-bold text-ink-soft">
            <EyeOff className="size-4" aria-hidden />
            {t("servers.hiddenBadge")}
          </span>
        )}
        <Button
          variant="ghost"
          size="sm"
          disabled={busy}
          onClick={() =>
            account.serverHidden ? actions.hideServer.mutate(false) : setConfirmHide(true)
          }
        >
          {account.serverHidden ? t("servers.unhide") : t("servers.hide")}
        </Button>
      </div>
      <ConfirmDialog
        open={confirmHide}
        onOpenChange={setConfirmHide}
        title={t("servers.hideTitle", { host: hostOfAddress(account.address) })}
        description={t("servers.hideBody")}
        confirmLabel={t("servers.hide")}
        loading={actions.hideServer.isPending}
        onConfirm={() =>
          actions.hideServer.mutate(true, { onSettled: () => setConfirmHide(false) })
        }
      />
      <ReportDialog
        subject={{ type: common.SubjectType.REMOTE_ACCOUNT, id: account.id }}
        open={reporting}
        onOpenChange={setReporting}
        label={account.address}
      />
      <ConfirmDialog
        open={confirmBlock}
        onOpenChange={setConfirmBlock}
        title={t("account.blockTitle", { address: account.address })}
        description={t("account.blockBody")}
        confirmLabel={t("account.block")}
        danger
        loading={actions.block.isPending}
        onConfirm={() =>
          actions.block.mutate(undefined, { onSettled: () => setConfirmBlock(false) })
        }
      />
    </div>
  );
}
