import { useEffect, useMemo, useRef, useState } from "react";
import { api, apiErrorMessage } from "../lib/api";
import {
  activityIds,
  chipSentence,
  chips,
  formatDay,
  formatDistance,
  formatDuration,
  formatPace,
  listFilters,
  pushTurn,
  type AiStatus,
  type AskRow,
  type ToolOutput,
  type Turn,
} from "../lib/ask";
import { useTranslation } from "../lib/i18n";
import type { DistanceUnit } from "../lib/units";
import type { Activity } from "../types";

type Answer = {
  question: string;
  text: string;
  result: ToolOutput | null;
  toolCalls: number | null; // null for chips (no AI)
};

type Props = {
  open: boolean;
  onClose: () => void;
  activities: Activity[];
  distanceUnit: DistanceUnit;
  onOpenActivity: (activity: Activity, effort?: { startS: number; endS: number }) => void;
  onCompare: (ids: number[]) => void;
  onShowInList: (filters: { sport?: string; dateFrom?: Date; dateTo?: Date }) => void;
};

const MAX_COMPARE = 4;

export function AskPanel({ open, onClose, activities, distanceUnit, onOpenActivity, onCompare, onShowInList }: Props) {
  const { t } = useTranslation();
  const inputRef = useRef<HTMLInputElement>(null);
  const [question, setQuestion] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [answer, setAnswer] = useState<Answer | null>(null);
  const [history, setHistory] = useState<Turn[]>([]);
  const [status, setStatus] = useState<AiStatus | null>(null);
  const [selected, setSelected] = useState<number[]>([]);

  const byId = useMemo(() => new Map(activities.map((a) => [a.id, a])), [activities]);
  const suggestions = useMemo(() => chips(new Date()), [open]); // eslint-disable-line react-hooks/exhaustive-deps

  useEffect(() => {
    if (!open) return;
    inputRef.current?.focus();
    api.aiStatus().then(setStatus).catch(() => setStatus({ key_source: "none", model: "" }));
    const onKey = (e: KeyboardEvent) => { if (e.key === "Escape") onClose(); };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [open, onClose]);

  if (!open) return null;
  const hasKey = status ? status.key_source !== "none" : true;

  async function runChip(id: string) {
    const chip = suggestions.find((c) => c.id === id);
    if (!chip || busy) return;
    setBusy(true); setError(null); setSelected([]);
    try {
      const result = await api.askTool(chip.tool, chip.input);
      setAnswer({ question: t(`ask.chip.${id}`), text: chipSentence(result, distanceUnit), result, toolCalls: null });
    } catch (e) {
      setError(apiErrorMessage(e, t("ask.error")));
    } finally {
      setBusy(false);
    }
  }

  async function submit() {
    const q = question.trim();
    if (!q || busy || !hasKey) return;
    setBusy(true); setError(null); setSelected([]);
    try {
      const res = await api.ask(q, history);
      setAnswer({ question: q, text: res.answer, result: res.result, toolCalls: res.tool_calls });
      setHistory((h) => pushTurn(h, { question: q, answer: res.answer }));
      setQuestion("");
    } catch (e) {
      setError(apiErrorMessage(e, t("ask.error")));
    } finally {
      setBusy(false);
    }
  }

  function toggle(id: number) {
    setSelected((s) => (s.includes(id) ? s.filter((x) => x !== id) : s.length < MAX_COMPARE ? [...s, id] : s));
  }

  const ids = activityIds(answer?.result ?? null);
  const rows = answer?.result && answer.result.kind !== "totals" ? answer.result.rows : [];

  return (
    <div className="settings-overlay ask-overlay">
      <div className="settings-backdrop" onClick={onClose} />
      <aside className="settings-drawer ask-drawer" role="dialog" aria-modal="true" aria-labelledby="ask-title">
        <div className="settings-drawer-header">
          <h3 id="ask-title">{t("ask.title")}</h3>
          <button className="icon-btn" onClick={onClose} aria-label={t("ask.close")}>&times;</button>
        </div>

        <form className="ask-form" onSubmit={(e) => { e.preventDefault(); void submit(); }}>
          <input
            id="ask-question"
            ref={inputRef}
            value={question}
            onChange={(e) => setQuestion(e.target.value)}
            placeholder={hasKey ? t("ask.placeholder") : t("ask.noKey")}
            disabled={!hasKey || busy}
            maxLength={500}
            autoComplete="off"
            aria-label={t("ask.placeholder")}
          />
          <button className="btn-primary" type="submit" disabled={!hasKey || busy || !question.trim()}>{t("ask.submit")}</button>
        </form>
        {!hasKey && <p className="small ask-hint">{t("ask.noKeyHint")}</p>}

        <div className="ask-chips" role="group" aria-label={t("ask.suggestions")}>
          {suggestions.map((c) => (
            <button key={c.id} type="button" className="ask-chip" disabled={busy} onClick={() => void runChip(c.id)}>
              {t(`ask.chip.${c.id}`)}
            </button>
          ))}
        </div>

        <div className="ask-answer" aria-live="polite" aria-busy={busy}>
          {busy && <p className="small ask-thinking"><span className="ask-spinner" aria-hidden="true" />{t("ask.thinking", { count: activities.length })}</p>}
          {error && !busy && <p className="ask-error" role="alert">{error}</p>}
          {answer && !busy && (
            <>
              <p className="ask-question small">{answer.question}</p>
              <p className="ask-text">{answer.text}</p>
              {answer.result?.kind === "totals" && <TotalsBars rows={answer.result.rows} unit={distanceUnit} />}
              {rows.length > 0 && (
                <ul className="ask-cards">
                  {rows.map((r) => (
                    <ResultCard
                      key={`${r.activity_id}-${r.effort ?? ""}`}
                      row={r}
                      activity={byId.get(r.activity_id)}
                      unit={distanceUnit}
                      checked={selected.includes(r.activity_id)}
                      disableCheck={!selected.includes(r.activity_id) && selected.length >= MAX_COMPARE}
                      onToggle={() => toggle(r.activity_id)}
                      onOpen={(a) => onOpenActivity(a, r.effort_start_offset_s != null && r.effort_end_offset_s != null
                        ? { startS: r.effort_start_offset_s, endS: r.effort_end_offset_s } : undefined)}
                    />
                  ))}
                </ul>
              )}
              {answer.result && answer.result.kind !== "totals" && answer.result.rows.length > 0 && (
                <div className="ask-actions">
                  <button className="btn-secondary" type="button"
                    onClick={() => onCompare(selected.length > 0 ? selected : ids.slice(0, MAX_COMPARE))}>
                    {selected.length > 0 ? t("ask.compareSelected", { count: selected.length }) : t("ask.compareTop", { count: Math.min(ids.length, MAX_COMPARE) })}
                  </button>
                  <button className="btn-secondary" type="button" onClick={() => onShowInList(listFilters(answer.result!))}>{t("ask.showInList")}</button>
                </div>
              )}
              <p className="small ask-meta">
                {answer.toolCalls == null ? t("ask.fromChip") : t("ask.toolCalls", { count: answer.toolCalls })}
              </p>
            </>
          )}
        </div>
      </aside>
    </div>
  );
}

function ResultCard({ row, activity, unit, checked, disableCheck, onToggle, onOpen }: {
  row: AskRow;
  activity: Activity | undefined;
  unit: DistanceUnit;
  checked: boolean;
  disableCheck: boolean;
  onToggle: () => void;
  onOpen: (a: Activity) => void;
}) {
  const { t } = useTranslation();
  const name = activity?.activity_name ?? `#${row.activity_id}`;
  const stats: string[] = [];
  if (row.effort && row.effort_duration_s != null) {
    stats.push(`${row.effort} ${formatDuration(row.effort_duration_s)}`);
    if (row.effort_pace_s_per_km != null) stats.push(formatPace(row.effort_pace_s_per_km, unit));
  } else {
    if (row.distance_km != null) stats.push(formatDistance(row.distance_km, unit));
    if (row.duration_s != null) stats.push(formatDuration(row.duration_s));
    if (row.avg_pace_s_per_km != null) stats.push(formatPace(row.avg_pace_s_per_km, unit));
  }
  if (row.elevation_gain_m != null && !row.effort) stats.push(`+${Math.round(row.elevation_gain_m)} m`);
  return (
    <li className="ask-card">
      <label className="ask-card-check" title={t("ask.addToCompare")}>
        <input type="checkbox" checked={checked} disabled={disableCheck} onChange={onToggle} aria-label={t("ask.addToCompare")} />
      </label>
      <div className="ask-card-body">
        <strong>{name}</strong>
        <span className="small">{formatDay(row.date)} · {row.sport}</span>
        <span className="ask-card-stats">{stats.join(" · ")}</span>
      </div>
      <button className="btn-secondary" type="button" disabled={!activity} onClick={() => activity && onOpen(activity)}>
        {t("ask.open")}
      </button>
    </li>
  );
}

function TotalsBars({ rows, unit }: { rows: { period: string; value: number; unit: string }[]; unit: DistanceUnit }) {
  const max = Math.max(...rows.map((r) => r.value), 0) || 1;
  const show = (r: { value: number; unit: string }) => (r.unit === "km" ? formatDistance(r.value, unit) : `${Math.round(r.value * 10) / 10} ${r.unit}`);
  return (
    <ul className="ask-bars">
      {rows.slice(-24).map((r) => (
        <li key={r.period}>
          <span className="ask-bar-label">{r.period}</span>
          <span className="ask-bar-track"><span className="ask-bar" style={{ width: `${(r.value / max) * 100}%` }} /></span>
          <span className="ask-bar-value">{show(r)}</span>
        </li>
      ))}
    </ul>
  );
}
