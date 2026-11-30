import type { live } from "@tokuly/api";
import { Gift, MessageSquare, Users } from "lucide-react";
import { useState } from "react";
import { useTranslation } from "react-i18next";
import { cn } from "#/lib/cn";
import { ChatPanel } from "../chat/chat-panel";
import { GiftsPane } from "./gifts-pane";
import { ViewersPane } from "./viewers-pane";

const PANES = [
  { key: "chat", icon: MessageSquare },
  { key: "viewers", icon: Users },
  { key: "gifts", icon: Gift },
] as const;

/**
 * The column beside a stream: its chat, who is watching, and the gifts it
 * received, one at a time. The chat stays mounted behind the others, so a
 * line being written survives a look at the viewers.
 */
export function SidePanel({ stream }: { stream: live.Stream }) {
  const { t } = useTranslation("live");
  const [pane, setPane] = useState<(typeof PANES)[number]["key"]>("chat");
  return (
    <div className="flex h-full min-h-0 flex-col">
      <div
        role="tablist"
        aria-label={t("control.panes.stream")}
        className="flex shrink-0 gap-1 border-b-2 border-line px-2 pt-2"
      >
        {PANES.map(({ key, icon: Icon }) => (
          <button
            key={key}
            type="button"
            role="tab"
            aria-selected={pane === key}
            onClick={() => setPane(key)}
            className={cn(
              "-mb-0.5 flex h-10 items-center gap-1.5 border-b-2 px-3 text-sm font-black",
              pane === key
                ? "border-brand text-ink"
                : "border-transparent text-ink-soft hover:text-ink",
            )}
          >
            <Icon className="size-4" />
            {t(`control.panes.${key}`)}
          </button>
        ))}
      </div>
      <div className={cn("min-h-0 flex-1 flex-col", pane === "chat" ? "flex" : "hidden")}>
        <ChatPanel stream={stream} />
      </div>
      {pane === "viewers" && <ViewersPane stream={stream} />}
      {pane === "gifts" && <GiftsPane stream={stream} />}
    </div>
  );
}
