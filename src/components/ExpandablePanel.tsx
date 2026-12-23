import { createContext, useCallback, useContext, useEffect, useMemo, useRef, useState, type KeyboardEvent as ReactKeyboardEvent, type ReactNode } from "react";
import { useTranslation } from "../lib/i18n";
import { neighborPanel, panelKeyAction } from "../lib/panels";

type Expanded = { id: string; height: number; viaButton: boolean };

type PanelsContext = {
  expanded: Expanded | null;
  /** After closing, put focus back on the expand button, if that is how full screen was opened. */
  returnFocus: boolean;
  expand: (id: string, viaButton: boolean) => void;
  move: (step: 1 | -1) => void;
  close: () => void;
  bar: BarProps;
};

type BarProps = {
  title: string;
  details: string[];
  smoothGraphs: boolean;
  onSmoothChange: (on: boolean) => void;
  onResetZoom: () => void;
};

const Context = createContext<PanelsContext | null>(null);

const panelElement = (id: string) => document.querySelector<HTMLElement>(`[data-panel-id="${id}"]`);

/** Lets the ExpandablePanels inside it go full screen, one at a time. `resetKey` closes it when it changes. */
export function ExpandablePanels({ resetKey, children, ...barProps }: BarProps & { resetKey: number; children: ReactNode }) {
  const [expanded, setExpanded] = useState<Expanded | null>(null);
  const [returnFocus, setReturnFocus] = useState(false);
  const expandedRef = useRef(expanded);
  expandedRef.current = expanded;

  const expand = useCallback((id: string, viaButton: boolean) => {
    // Measured before it leaves the page flow, so a placeholder can hold its place.
    setExpanded({ id, height: panelElement(id)?.offsetHeight ?? 0, viaButton });
  }, []);
  const close = useCallback(() => {
    setReturnFocus(!!expandedRef.current?.viaButton);
    setExpanded(null);
  }, []);
  const move = useCallback((step: 1 | -1) => {
    const now = expandedRef.current;
    if (!now) return;
    const ids = [...document.querySelectorAll<HTMLElement>("[data-panel-id]")].map((el) => el.dataset.panelId as string);
    const next = neighborPanel(ids, now.id, step);
    if (next !== now.id) expand(next, now.viaButton);
  }, [expand]);

  useEffect(() => { setExpanded(null); }, [resetKey]);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.repeat || document.querySelector(".settings-overlay")) return; // Settings or Ask panel is open
      const target = e.target as HTMLElement | null;
      const hovered = document.querySelector<HTMLElement>("[data-panel-id]:hover")?.dataset.panelId ?? null;
      const action = panelKeyAction({
        key: e.key, shiftKey: e.shiftKey, metaKey: e.metaKey, ctrlKey: e.ctrlKey, altKey: e.altKey,
        targetTag: target?.tagName ?? "", targetType: (target as HTMLInputElement | null)?.type,
      }, expandedRef.current?.id ?? null, hovered);
      if (!action) return;
      e.preventDefault();
      if (action.type === "expand") expand(action.id, false);
      else if (action.type === "move") move(action.step);
      else close();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [expand, move, close]);

  const value = useMemo(
    () => ({ expanded, returnFocus, expand, move, close, bar: barProps }),
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [expanded, returnFocus, expand, move, close, ...Object.values(barProps)]
  );
  return <Context.Provider value={value}>{children}</Context.Provider>;
}

export function usePanelExpanded(id: string): boolean {
  return useContext(Context)?.expanded?.id === id;
}

/**
 * A panel with a full-screen button. It is enlarged in place, never moved or drawn again, so what is
 * inside (such as the map and its playback) carries on. `timeAxis` adds the smoothing and zoom controls.
 */
export function ExpandablePanel({ id, title, className = "", timeAxis = false, headerExtra, children }: {
  id: string;
  title: string;
  className?: string;
  timeAxis?: boolean;
  headerExtra?: ReactNode;
  children: ReactNode;
}) {
  const { t } = useTranslation();
  const panels = useContext(Context);
  const isExpanded = panels?.expanded?.id === id;
  const panelRef = useRef<HTMLElement | null>(null);
  const buttonRef = useRef<HTMLButtonElement | null>(null);
  const wasExpanded = useRef(false);

  useEffect(() => {
    if (isExpanded) panelRef.current?.focus({ preventScroll: true });
    else if (wasExpanded.current && panels && !panels.expanded && panels.returnFocus) buttonRef.current?.focus({ preventScroll: true });
    wasExpanded.current = isExpanded;
  }, [isExpanded, panels]);

  // The rest of the page is covered, so Tab stays inside.
  const keepFocusInside = (e: ReactKeyboardEvent) => {
    if (!isExpanded || e.key !== "Tab" || !panelRef.current) return;
    const items = [...panelRef.current.querySelectorAll<HTMLElement>("a[href], button:not(:disabled), input:not(:disabled), select, [tabindex='0']")];
    if (!items.length) return;
    const first = items[0], last = items[items.length - 1], active = document.activeElement;
    if (e.shiftKey && (active === first || active === panelRef.current)) { e.preventDefault(); last.focus(); }
    else if (!e.shiftKey && active === last) { e.preventDefault(); first.focus(); }
  };

  return (
    <>
      {isExpanded && <div className="panel-placeholder" style={{ height: panels?.expanded?.height }} aria-hidden="true" />}
      <section
        ref={panelRef}
        className={`panel expandable-panel ${className}${isExpanded ? " expanded" : ""}`}
        data-panel-id={id}
        role={isExpanded ? "dialog" : undefined}
        aria-modal={isExpanded || undefined}
        aria-label={title}
        tabIndex={-1}
        onKeyDown={keepFocusInside}
      >
        {isExpanded && panels && (
          <div className="fullscreen-bar">
            <div className="fullscreen-run">
              <strong>{panels.bar.title}</strong>
              {panels.bar.details.map((d) => <span key={d}>{d}</span>)}
            </div>
            <div className="fullscreen-actions">
              {timeAxis && (
                <>
                  <label className="detail-toggle-badge" title={t("detail.smoothGraphsTooltip")}>
                    <input type="checkbox" checked={panels.bar.smoothGraphs} onChange={(e) => panels.bar.onSmoothChange(e.target.checked)} />
                    <span>{t("detail.smoothGraphs")}</span>
                  </label>
                  <button type="button" className="btn-secondary" onClick={panels.bar.onResetZoom}>{t("detail.resetZoom")}</button>
                </>
              )}
              <button type="button" className="icon-btn" onClick={() => panels.move(-1)} title={t("fullscreen.previous")} aria-label={t("fullscreen.previous")}><Icon d="M15 18l-6-6 6-6" /></button>
              <button type="button" className="icon-btn" onClick={() => panels.move(1)} title={t("fullscreen.next")} aria-label={t("fullscreen.next")}><Icon d="M9 18l6-6-6-6" /></button>
              <button type="button" className="icon-btn" onClick={panels.close} title={t("fullscreen.close")} aria-label={t("fullscreen.close")}><Icon d="M18 6L6 18M6 6l12 12" /></button>
            </div>
          </div>
        )}
        <div className="panel-head">
          <h3>{title}</h3>
          {headerExtra}
          {panels && !isExpanded && (
            <button ref={buttonRef} type="button" className="icon-btn panel-expand-btn" onClick={() => panels.expand(id, true)}
              title={t("fullscreen.open")} aria-label={t("fullscreen.openNamed", { title })}>
              <Icon d="M8 3H5a2 2 0 0 0-2 2v3M16 3h3a2 2 0 0 1 2 2v3M8 21H5a2 2 0 0 1-2-2v-3M16 21h3a2 2 0 0 0 2-2v-3" />
            </button>
          )}
        </div>
        {children}
      </section>
    </>
  );
}

function Icon({ d }: { d: string }) {
  return (
    <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
      <path d={d} />
    </svg>
  );
}
