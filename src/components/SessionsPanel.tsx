import { useCallback, useEffect, useState, type ReactNode } from "react";
import ReactECharts from "echarts-for-react";
import { apiErrorMessage } from "../lib/api";
import { formatDay } from "../lib/ask";
import { useTranslation } from "../lib/i18n";
import { bestPerDay, sessionDay, trackerLink, type LoggedSession, type SessionsStatus } from "../lib/sessions";

export type SessionMetric<T> = { key: string; label: string; unit: string; value: (session: T) => number | null };
export type SessionColumn<T> = { label: string; numeric?: boolean; cell: (session: T) => ReactNode };

/** Logged or video-reviewed sessions, read from a file in a folder the user names. */
export function SessionsPanel<T extends LoggedSession>({ id, title, empty, load, save, metrics, headline, columns, group, theme }: {
  id: string;
  title: string;
  /** What to enter when no folder is saved. */
  empty: string;
  load: () => Promise<SessionsStatus<T>>;
  save: (source: string | null) => Promise<void>;
  metrics: SessionMetric<T>[];
  headline: (session: T) => string;
  /** Columns after the date. */
  columns: SessionColumn<T>[];
  /** Shows one group at a time, with a picker, and charts the best of each day. */
  group?: { label: string; of: (session: T) => string };
  theme: "light" | "dark";
}) {
  const { t } = useTranslation();
  const [status, setStatus] = useState<SessionsStatus<T> | null>(null);
  const [metricKey, setMetricKey] = useState(metrics[0].key);
  const [picked, setPicked] = useState<string | null>(null);
  const [editing, setEditing] = useState(false);
  const [source, setSource] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const fallback = t("weight.requestFailed");

  const refresh = useCallback(async () => {
    try {
      setStatus(await load());
    } catch (e) {
      setError(apiErrorMessage(e, fallback));
    }
  }, [load, fallback]);

  // The file changes outside the app, so read it again on returning to the page.
  useEffect(() => {
    void refresh();
    const onFocus = () => void refresh();
    window.addEventListener("focus", onFocus);
    return () => window.removeEventListener("focus", onFocus);
  }, [refresh]);

  async function saveSource(value: string | null) {
    setBusy(true);
    setError(null);
    try {
      await save(value);
      setSource("");
      setEditing(false);
    } catch (e) {
      setError(apiErrorMessage(e, fallback));
    } finally {
      await refresh();
      setBusy(false);
    }
  }

  const all = status?.data?.sessions ?? [];
  const groups = group ? [...new Set(all.map(group.of))].sort() : [];
  // The last exercise done, until another is picked.
  const shown = picked !== null && groups.includes(picked) ? picked : group && all.length ? group.of(all[all.length - 1]) : null;
  const sessions = group ? all.filter((s) => group.of(s) === shown) : all;
  const latest = sessions[sessions.length - 1];
  const metric = metrics.find((m) => m.key === metricKey) ?? metrics[0];
  const day = (s: T) => formatDay(sessionDay(s));
  const points = group ? bestPerDay(sessions, metric.value).map((p) => ({ ...p, day: formatDay(p.day) }))
    : sessions.map((s) => ({ day: day(s), value: metric.value(s) }));
  const link = trackerLink(status?.data?.tracker_url);
  const formOpen = editing || (!!status && !status.source);

  return (
    <section className="panel squat-panel" aria-labelledby={`${id}-title`}>
      <div className="milestones-head">
        <h3 id={`${id}-title`}>{title}</h3>
        {latest && (
          <div className="milestones-range" role="group" aria-label={t("weight.measurement")}>
            {metrics.map((m) => (
              <button key={m.key} type="button" className={`ask-chip${metric === m ? " active" : ""}`}
                aria-pressed={metric === m} onClick={() => setMetricKey(m.key)}>
                {m.label}
              </button>
            ))}
          </div>
        )}
      </div>

      {(error ?? status?.error) && <p className="garmin-error" role="alert">{error ?? status?.error}</p>}

      {latest && (
        <>
          {group && (
            <div className="squat-verdict">
              <label className="small" htmlFor={`${id}-group`}>{group.label}</label>{" "}
              <select id={`${id}-group`} value={shown ?? ""} onChange={(e) => setPicked(e.target.value)}>
                {groups.map((g) => <option key={g}>{g}</option>)}
              </select>
            </div>
          )}
          <div className="weight-headline">
            <span className="weight-average">{headline(latest)}</span>
            <span className="small">{day(latest)}</span>
          </div>
          {latest.verdict && <p className="squat-verdict">{latest.verdict}</p>}
          {latest.fix && <p className="squat-verdict"><strong>{t("squats.workOn")}</strong> {latest.fix}</p>}
          <ReactECharts notMerge style={{ height: 200, width: "100%" }}
            option={chartOption(points.map((p) => p.day), points.map((p) => p.value), metric, theme === "dark")} />
          <div className="records-table-wrap">
            <table className="records-table squat-table">
              <thead>
                <tr>
                  <th>{t("squats.date")}</th>
                  {columns.map((c) => <th key={c.label}>{c.label}</th>)}
                </tr>
              </thead>
              <tbody>
                {[...sessions].reverse().map((s) => (
                  <tr key={s.id}>
                    <td className="num">{day(s)}</td>
                    {columns.map((c) => <td key={c.label} className={c.numeric ? "num" : undefined}>{c.cell(s)}</td>)}
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        </>
      )}
      {link && <p className="small"><a href={link} target="_blank" rel="noreferrer noopener">{t("squats.frames")}</a></p>}

      {formOpen ? (
        <form className="garmin-key-form" onSubmit={(e) => {
          e.preventDefault();
          if (source.trim()) void saveSource(source.trim());
        }}>
          {!status?.source && <p>{empty}</p>}
          <label className="small" htmlFor={`${id}-source`}>{t("squats.sourceLabel")}</label>
          <div className="garmin-key-row">
            <input id={`${id}-source`} type="text" value={source} onChange={(e) => setSource(e.target.value)}
              placeholder="~/…" autoComplete="off" spellCheck={false} disabled={busy} aria-describedby={`${id}-source-hint`} />
            <button className="btn-primary" type="submit" disabled={busy || !source.trim()}>{t("sidebar.save")}</button>
          </div>
          <p className="small" id={`${id}-source-hint`}>{t("squats.sourceHint")}</p>
          {status?.source && (
            <div className="garmin-actions">
              <button type="button" className="btn-secondary" disabled={busy} onClick={() => void saveSource(null)}>{t("weight.disconnect")}</button>
              <button type="button" className="btn-secondary" onClick={() => { setEditing(false); setSource(""); setError(null); }}>{t("sidebar.cancel")}</button>
            </div>
          )}
        </form>
      ) : status?.source && (
        <p className="small weight-source">
          {t("weight.folder", { name: status.source })}
          <button type="button" className="link-btn" onClick={() => setEditing(true)}>{t("weight.change")}</button>
        </p>
      )}
    </section>
  );
}

function chartOption(days: string[], values: (number | null)[], metric: { label: string; unit: string }, isDark: boolean) {
  const axisColor = isDark ? "#8899b8" : "#64748b";
  const gridLine = isDark ? "rgba(100, 140, 220, 0.08)" : "rgba(0, 0, 0, 0.06)";
  const axisLabel = { color: axisColor, fontSize: 11 };
  // Seconds are short enough that whole numbers would hide the difference.
  const digits = metric.unit === " s" ? 1 : 0;
  return {
    aria: { enabled: true },
    tooltip: {
      trigger: "axis",
      backgroundColor: isDark ? "rgba(14, 22, 45, 0.95)" : "rgba(255, 255, 255, 0.95)",
      borderColor: isDark ? "rgba(100, 140, 220, 0.2)" : "rgba(0, 0, 0, 0.08)",
      textStyle: { color: isDark ? "#e2e8f4" : "#0f172a", fontSize: 12 },
      valueFormatter: (v: number | null) => (v === null || v === undefined ? "–" : `${v.toFixed(digits)}${metric.unit}`),
    },
    grid: { left: 48, right: 16, top: 16, bottom: 28 },
    xAxis: { type: "category", data: days, axisLabel: { ...axisLabel, hideOverlap: true }, axisLine: { lineStyle: { color: gridLine } } },
    yAxis: { type: "value", axisLabel, splitLine: { lineStyle: { color: gridLine } } },
    series: [{ name: metric.label, type: "bar", barMaxWidth: 48, itemStyle: { color: "#06b6d4", borderRadius: [4, 4, 0, 0] }, data: values }],
  };
}
