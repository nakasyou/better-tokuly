import { useRouter } from "@tanstack/react-router";
import {
  ArrowLeftToLine,
  ArrowRightToLine,
  ChevronLeft,
  ChevronsLeftRight,
  ChevronsRightLeft,
  CircleHelp,
  GripVertical,
  MoreHorizontal,
  Trash2,
} from "lucide-react";
import {
  type KeyboardEvent,
  type MouseEvent,
  type PointerEvent as ReactPointerEvent,
  Suspense,
  useEffect,
  useRef,
  useState,
} from "react";
import { Button } from "#/components/ui/button";
import { Menu } from "#/components/ui/menu";
import { EmptyState } from "#/components/ui/page";
import type { SortableGrip } from "#/components/ui/sortable";
import { PaneSpinner } from "#/components/ui/spinner";
import { cn } from "#/lib/cn";
import { useTranslation } from "#/lib/use-translation";
import {
  DECK_NAMESPACES,
  DeckColumnContext,
  type DeckDetail,
  deckColumnKind,
  deckDetailAt,
} from "#/seams/deck";
import { clampWidth, type DeckColumn, MAX_WIDTH, MIN_WIDTH, WIDTH_STEP } from "./layout";

export interface ColumnFrameProps {
  column: DeckColumn;
  /** 0 for the leftmost. */
  position: number;
  count: number;
  grip: SortableGrip;
  dragging: boolean;
  onMove(by: number): void;
  onRemove(): void;
  onWidth(width: number): void;
  onRetitle(title: string): void;
}

/** The name a column goes by: what it shows, or its kind. */
export function useColumnTitle(column: DeckColumn): string {
  const { t } = useTranslation("deck");
  const { t: name } = useTranslation(DECK_NAMESPACES, { useSuspense: false });
  const kind = deckColumnKind(column.kind);
  return column.title || (kind ? name(kind.label) : t("unknown.title"));
}

/** How many pages deep a column goes before the oldest ones are let go. */
const MAX_DETAILS = 20;

/**
 * One column of the deck: a header to grab it by (the arrow keys move it
 * too) with its menu, the area's view inside, and an edge to drag (or arrow)
 * to make it wider or narrower.
 *
 * A note or a profile opened from the column opens inside it, over its view
 * (which stays as it was, scrolled where it was): the header's back button,
 * or Escape, goes back. These pages are not kept with the layout.
 *
 * What the column shows knows whether it is on screen (`onScreen`): a column
 * the deck has scrolled sideways out of view (less than half of it showing),
 * or a view under a page opened over it, is not being looked at.
 */
export function ColumnFrame({
  column,
  position,
  count,
  grip,
  dragging,
  onMove,
  onRemove,
  onWidth,
  onRetitle,
}: ColumnFrameProps) {
  const { t } = useTranslation("deck");
  const kind = deckColumnKind(column.kind);
  const title = useColumnTitle(column);
  const [resizing, setResizing] = useState<number | null>(null);
  const width = resizing ?? column.width;
  const Icon = kind?.icon ?? CircleHelp;
  const router = useRouter();
  const [details, setDetails] = useState<DeckDetail[]>([]);
  const detail = details.at(-1);
  const frame = useRef<HTMLElement>(null);
  const onScreen = useHalfInView(frame);
  /** What had the focus when each page was opened, to give it back on the way back. */
  const openers = useRef<(Element | null)[]>([]);

  // The focus moves to the column itself: what had it (the link) is about to be hidden, and the
  // column is where Escape goes back.
  const open = (href: string) => {
    const next = deckDetailAt(router, href);
    if (!next) return false;
    openers.current = [...openers.current, document.activeElement].slice(-MAX_DETAILS);
    setDetails((current) => [...current, next].slice(-MAX_DETAILS));
    frame.current?.focus();
    return true;
  };
  // Back, the focus returns to what opened the page when it is there again (the link in the
  // column's own view), or else to the column.
  const back = () => {
    const opener = openers.current.at(-1);
    openers.current = openers.current.slice(0, -1);
    setDetails((current) => current.slice(0, -1));
    requestAnimationFrame(() => {
      const target =
        opener instanceof HTMLElement &&
        opener !== frame.current &&
        frame.current?.contains(opener) &&
        !opener.closest("[inert]")
          ? opener
          : frame.current;
      target?.focus();
    });
  };

  // A link the column can show opens inside it (a plain click: with a modifier key it goes where
  // the browser takes it), also one meant for a new tab: a chat message links every address that
  // way, and a note of this app belongs in the column. Another site, or a page of the app the
  // column cannot show, still goes where the link says.
  const openLinksHere = (event: MouseEvent<HTMLElement>) => {
    if (event.button !== 0 || event.metaKey || event.ctrlKey || event.shiftKey || event.altKey)
      return;
    const link = (event.target as Element).closest<HTMLAnchorElement>("a[href]");
    if (!link || link.hasAttribute("download")) return;
    if (open(link.href)) {
      event.preventDefault();
      return;
    }
    // A page of this app the column cannot show, from a link meant for a new tab (a chat
    // message's): a new tab, as the link says. Left alone, the link's own handler would take the
    // whole app there, away from the deck.
    if (link.target === "_blank" && new URL(link.href).origin === window.location.origin) {
      event.preventDefault();
      window.open(link.href, "_blank", "noopener");
    }
  };

  const onKeyDown = (event: KeyboardEvent<HTMLElement>) => {
    if (event.key === "Escape" && detail && !event.defaultPrevented && !typing(event.target)) {
      event.preventDefault();
      back();
      return;
    }
    scrollWithKeys(event);
  };

  return (
    <div className="flex h-full">
      <section
        ref={frame}
        data-deck-column={column.id}
        aria-label={title}
        tabIndex={-1}
        onKeyDown={onKeyDown}
        style={{ width }}
        className={cn(
          "flex h-full flex-col overflow-hidden rounded-card border-2 border-line bg-bg outline-none",
          "focus-visible:border-brand focus-visible:ring-[3px] focus-visible:ring-brand/40",
          dragging && "border-brand",
        )}
      >
        <header className="flex h-12 shrink-0 items-center gap-1.5 border-b-2 border-line bg-surface pr-1.5 pl-1">
          {detail && (
            <button
              type="button"
              onClick={back}
              aria-label={t("column.back", { title })}
              className="grid size-8 shrink-0 place-items-center rounded-xl text-ink-soft hover:bg-surface-2 hover:text-ink"
            >
              <ChevronLeft className="size-5" />
            </button>
          )}
          <button
            type="button"
            {...grip}
            aria-label={t("column.grip", { title })}
            title={t("column.gripHint")}
            className="grid size-8 shrink-0 place-items-center rounded-xl text-ink-faint hover:bg-surface-2 hover:text-ink"
          >
            <GripVertical className="size-4" />
          </button>
          <span
            className={cn(
              "grid size-7 shrink-0 place-items-center rounded-lg border-2 border-ink text-[#17122b]",
              kind?.tint ?? "bg-surface-2",
            )}
          >
            <Icon className="size-4" />
          </span>
          <h2 className="min-w-0 flex-1 truncate font-black">{title}</h2>
          <Menu
            trigger={
              <Button
                variant="ghost"
                size="icon-sm"
                data-deck-menu=""
                aria-label={t("column.menu", { title })}
                aria-keyshortcuts="M"
              >
                <MoreHorizontal className="size-5" />
              </Button>
            }
            actions={[
              {
                label: t("column.moveLeft"),
                icon: <ArrowLeftToLine />,
                disabled: position === 0,
                onSelect: () => onMove(-1),
              },
              {
                label: t("column.moveRight"),
                icon: <ArrowRightToLine />,
                disabled: position === count - 1,
                onSelect: () => onMove(1),
              },
              {
                label: t("column.wider"),
                icon: <ChevronsLeftRight />,
                disabled: column.width >= MAX_WIDTH,
                onSelect: () => onWidth(column.width + WIDTH_STEP * 2),
              },
              {
                label: t("column.narrower"),
                icon: <ChevronsRightLeft />,
                disabled: column.width <= MIN_WIDTH,
                onSelect: () => onWidth(column.width - WIDTH_STEP * 2),
              },
              { label: t("column.remove"), icon: <Trash2 />, danger: true, onSelect: onRemove },
            ]}
          />
        </header>
        <div className="relative min-h-0 flex-1" onClickCapture={openLinksHere}>
          {/* Hidden, not taken out of the layout: it keeps its scroll position for the way back. */}
          <div inert={detail !== undefined} className={cn("h-full", detail && "invisible")}>
            <DeckColumnContext.Provider
              value={{ retitle: onRetitle, open, onScreen: onScreen && !detail }}
            >
              <Suspense fallback={<PaneSpinner />}>
                {kind ? (
                  <kind.Body params={column.params} columnId={column.id} />
                ) : (
                  <EmptyState emoji="🧩" title={t("unknown.title")} body={t("unknown.body")} />
                )}
              </Suspense>
            </DeckColumnContext.Provider>
          </div>
          {detail && (
            <div className="absolute inset-0">
              <DeckColumnContext.Provider value={{ retitle: () => {}, open, back, onScreen }}>
                <Suspense fallback={<PaneSpinner />}>
                  <detail.kind.Body
                    key={`${details.length}:${detail.href}`}
                    params={detail.params}
                  />
                </Suspense>
              </DeckColumnContext.Provider>
            </div>
          )}
        </div>
      </section>
      <ResizeEdge
        title={title}
        width={width}
        onResizing={setResizing}
        onResized={(next) => {
          setResizing(null);
          onWidth(next);
        }}
      />
    </div>
  );
}

/** Whether at least half of `element` is in the window (the deck's sideways scroll included). */
function useHalfInView(element: { current: HTMLElement | null }): boolean {
  // Not on screen until the browser has said so: nothing is read in a column that only might be.
  const [inView, setInView] = useState(false);
  useEffect(() => {
    const target = element.current;
    if (!target) return;
    const observer = new IntersectionObserver(
      ([entry]) => setInView((entry?.intersectionRatio ?? 0) >= 0.5),
      { threshold: [0, 0.5, 1] },
    );
    observer.observe(target);
    return () => observer.disconnect();
  }, [element]);
  return inView;
}

/**
 * The column itself has the focus (it was jumped to): the keys that scroll
 * move its view, as they would with the view focused.
 */
function scrollWithKeys(event: KeyboardEvent<HTMLElement>): void {
  if (event.target !== event.currentTarget || event.altKey || event.ctrlKey || event.metaKey)
    return;
  // The view on screen: a page opened in the column hides the column's own.
  const view = [...event.currentTarget.querySelectorAll<HTMLElement>("[data-deck-scroll]")].find(
    (each) => !each.closest("[inert]"),
  );
  if (!view) return;
  const page = view.clientHeight * 0.85;
  const by: Record<string, number> = {
    ArrowDown: 64,
    ArrowUp: -64,
    PageDown: page,
    PageUp: -page,
    " ": event.shiftKey ? -page : page,
    Home: -view.scrollHeight,
    End: view.scrollHeight,
  };
  const top = by[event.key];
  if (top === undefined) return;
  event.preventDefault();
  view.scrollBy({ top });
}

/** Whether a key went to something being typed into. */
function typing(target: EventTarget): boolean {
  return (
    target instanceof HTMLElement &&
    (target.isContentEditable || target.matches("input, textarea, select"))
  );
}

/** The edge between a column and the next: drag it, or focus it and press the arrow keys. */
function ResizeEdge({
  title,
  width,
  onResizing,
  onResized,
}: {
  title: string;
  width: number;
  onResizing(width: number): void;
  onResized(width: number): void;
}) {
  const { t } = useTranslation("deck");
  const start = useRef<{ x: number; width: number } | null>(null);

  const onPointerDown = (event: ReactPointerEvent<HTMLDivElement>) => {
    if (event.pointerType === "mouse" && event.button !== 0) return;
    event.currentTarget.setPointerCapture(event.pointerId);
    start.current = { x: event.clientX, width };
  };
  const widthAt = (x: number) =>
    start.current ? clampWidth(start.current.width + x - start.current.x) : width;

  const onKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    const next: Record<string, number> = {
      ArrowLeft: width - WIDTH_STEP,
      ArrowRight: width + WIDTH_STEP,
      Home: MIN_WIDTH,
      End: MAX_WIDTH,
    };
    const target = next[event.key];
    if (target === undefined) return;
    event.preventDefault();
    onResized(clampWidth(target));
  };

  return (
    // A focusable separator is a control (WAI-ARIA "window splitter"): the arrow keys resize.
    // biome-ignore lint/a11y/useSemanticElements: <hr> cannot be focused and dragged.
    <div
      role="separator"
      aria-orientation="vertical"
      aria-label={t("column.resize", { title })}
      aria-valuenow={width}
      aria-valuemin={MIN_WIDTH}
      aria-valuemax={MAX_WIDTH}
      tabIndex={0}
      onKeyDown={onKeyDown}
      onPointerDown={onPointerDown}
      onPointerMove={(event) => start.current && onResizing(widthAt(event.clientX))}
      onPointerUp={(event) => {
        if (!start.current) return;
        const next = widthAt(event.clientX);
        start.current = null;
        onResized(next);
      }}
      onPointerCancel={() => {
        const from = start.current?.width;
        start.current = null;
        if (from !== undefined) onResized(from);
      }}
      className="group grid w-3 shrink-0 cursor-col-resize touch-none place-items-center outline-none"
    >
      <span className="h-12 w-1 rounded-full bg-line transition-colors group-hover:bg-ink-faint group-focus-visible:bg-brand" />
    </div>
  );
}
