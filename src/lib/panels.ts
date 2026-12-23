/** Rules for full-screen panels: which key does what, and the order panels are visited in. */

export type PanelKey = {
  key: string;
  shiftKey: boolean;
  metaKey: boolean;
  ctrlKey: boolean;
  altKey: boolean;
  targetTag: string;
  /** `type` of the target when it is an <input>. */
  targetType?: string;
};

export type PanelAction =
  | { type: "expand"; id: string }
  | { type: "close" }
  | { type: "move"; step: 1 | -1 };

const NOT_TYPED_IN = new Set(["checkbox", "radio", "range", "button"]);

function isTextField(tag: string, type?: string): boolean {
  if (tag === "INPUT") return !NOT_TYPED_IN.has(type ?? "");
  return tag === "TEXTAREA" || tag === "SELECT";
}

/** The next (`1`) or previous (`-1`) panel, wrapping around at the ends. */
export function neighborPanel(ids: string[], current: string, step: 1 | -1): string {
  const index = ids.indexOf(current);
  return index < 0 ? current : ids[(index + step + ids.length) % ids.length];
}

export function panelKeyAction(e: PanelKey, expandedId: string | null, hoveredId: string | null): PanelAction | null {
  if (e.metaKey || e.ctrlKey || e.altKey) return null;
  if (e.key === "Escape") return expandedId ? { type: "close" } : null;
  if (isTextField(e.targetTag.toUpperCase(), e.targetType)) return null;
  if (e.key.toLowerCase() === "f") {
    if (expandedId) return { type: "close" };
    return hoveredId ? { type: "expand", id: hoveredId } : null;
  }
  // Plain arrows belong to the map playback.
  if (expandedId && e.shiftKey && e.key === "ArrowRight") return { type: "move", step: 1 };
  if (expandedId && e.shiftKey && e.key === "ArrowLeft") return { type: "move", step: -1 };
  return null;
}
