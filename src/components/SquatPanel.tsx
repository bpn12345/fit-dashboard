import { useCallback, useEffect, useState } from "react";
import ReactECharts from "echarts-for-react";
import { api, apiErrorMessage } from "../lib/api";
import { formatDay } from "../lib/ask";
import { useTranslation } from "../lib/i18n";
import {
  metricValue, runMetersBefore, SQUAT_METRICS, trackerLink,
  type SquatMetric, type SquatSession, type SquatStatus,
} from "../lib/squats";
import { convertDistanceMeters, distanceLabel, type DistanceUnit } from "../lib/units";
import { massLabel } from "../lib/weight";
import type { Activity } from "../types";

const RUN_DAYS = 3;

/** Squat sessions from the video reviews, beside the running done just before each one. */
export function SquatPanel({ activities, distanceUnit, theme }: {
  activities: Activity[];
  distanceUnit: DistanceUnit;
  theme: "light" | "dark";
}) {
  const { t } = useTranslation();
  const [status, setStatus] = useState<SquatStatus | null>(null);
  const [metric, setMetric] = useState<SquatMetric>("weight_lb");
  const [editing, setEditing] = useState(false);
  const [source, setSource] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const fallback = t("weight.requestFailed");

  const load = useCallback(async () => {
    try {
      setStatus(await api.squatStatus());
    } catch (e) {
      setError(apiErrorMessage(e, fallback));
    }
  }, [fallback]);

  // The file changes outside the app, so read it again on returning to the page.
  useEffect(() => {
    void load();
    const onFocus = () => void load();
    window.addEventListener("focus", onFocus);
    return () => window.removeEventListener("focus", onFocus);
  }, [load]);

  async function saveSource(value: string | null) {
    setBusy(true);
    setError(null);
    try {
      await api.setSquatSource(value);
      setSource("");
      setEditing(false);
    } catch (e) {
      setError(apiErrorMessage(e, fallback));
    } finally {
      await load();
      setBusy(false);
    }
  }

  const sessions = status?.data?.sessions ?? [];
  const latest = sessions[sessions.length - 1];
  const mass = massLabel(distanceUnit);
  const loadText = (s: SquatSession) => `${Math.round(metricValue(s, "weight_lb", distanceUnit) ?? 0)} ${mass} × ${s.reps}`;
  const day = (s: SquatSession) => formatDay(s.recorded_at.slice(0, 10));
  const degrees = (v: number | null) => (v === null ? "–" : `${v.toFixed(0)}°`);
  const seconds = (v: number | null) => (v === null ? "–" : v.toFixed(1));
  const link = trackerLink(status?.data?.tracker_url);
  const formOpen = editing || (!!status && !status.source);

  return (
    <section className="panel squat-panel" aria-labelledby="squat-title">
      <div className="milestones-head">
        <h3 id="squat-title">{t("squats.title")}</h3>
        {latest && (
          <div className="milestones-range" role="group" aria-label={t("weight.measurement")}>
            {SQUAT_METRICS.map((m) => (
              <button key={m} type="button" className={`ask-chip${metric === m ? " active" : ""}`}
                aria-pressed={metric === m} onClick={() => setMetric(m)}>
                {t(`squats.metric.${m}`)}
              </button>
            ))}
          </div>
        )}
      </div>

      {(error ?? status?.error) && <p className="garmin-error" role="alert">{error ?? status?.error}</p>}

      {latest && (
        <>
          <div className="weight-headline">
            <span className="weight-average">{loadText(latest)}</span>
            <span className="small">{day(latest)}</span>
          </div>
          {latest.verdict && <p className="squat-verdict">{latest.verdict}</p>}
          <ReactECharts notMerge style={{ height: 200, width: "100%" }}
            option={chartOption(sessions, metric, distanceUnit, theme === "dark", t(`squats.metric.${metric}`))} />
          <div className="records-table-wrap">
            <table className="records-table squat-table">
              <thead>
                <tr>
                  <th>{t("squats.date")}</th>
                  <th>{t("squats.load")}</th>
                  <th>{t("squats.tempo")}</th>
                  <th>{t("squats.metric.avg_lean_bottom_deg")}</th>
                  <th>{t("squats.metric.avg_extra_lean_deg")}</th>
                  <th>{t("squats.runsBefore", { days: RUN_DAYS })}</th>
                  <th>{t("squats.safetyArms")}</th>
                </tr>
              </thead>
              <tbody>
                {[...sessions].reverse().map((s) => (
                  <tr key={s.id}>
                    <td className="num">{day(s)}</td>
                    <td className="num">{loadText(s)}{s.weight_status !== "Confirmed" && <span className="small"> ({s.weight_status.toLowerCase()})</span>}</td>
                    <td className="num">{seconds(s.avg_down_s)} / {seconds(s.avg_up_s)}</td>
                    <td className="num">{degrees(s.avg_lean_bottom_deg)}</td>
                    <td className="num">{degrees(s.avg_extra_lean_deg)}</td>
                    <td className="num">{convertDistanceMeters(runMetersBefore(s, activities, RUN_DAYS), distanceUnit).toFixed(1)} {distanceLabel(distanceUnit)}</td>
                    <td>{s.safety_arms ?? "–"}</td>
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
          {!status?.source && <p>{t("squats.empty")}</p>}
          <label className="small" htmlFor="squat-source">{t("squats.sourceLabel")}</label>
          <div className="garmin-key-row">
            <input id="squat-source" type="text" value={source} onChange={(e) => setSource(e.target.value)}
              placeholder="~/…" autoComplete="off" spellCheck={false} disabled={busy} aria-describedby="squat-source-hint" />
            <button className="btn-primary" type="submit" disabled={busy || !source.trim()}>{t("sidebar.save")}</button>
          </div>
          <p className="small" id="squat-source-hint">{t("squats.sourceHint")}</p>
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

function chartOption(sessions: SquatSession[], metric: SquatMetric, distanceUnit: DistanceUnit, isDark: boolean, name: string) {
  const axisColor = isDark ? "#8899b8" : "#64748b";
  const gridLine = isDark ? "rgba(100, 140, 220, 0.08)" : "rgba(0, 0, 0, 0.06)";
  const axisLabel = { color: axisColor, fontSize: 11 };
  const unit = metric === "weight_lb" ? ` ${massLabel(distanceUnit)}` : "°";
  return {
    aria: { enabled: true },
    tooltip: {
      trigger: "axis",
      backgroundColor: isDark ? "rgba(14, 22, 45, 0.95)" : "rgba(255, 255, 255, 0.95)",
      borderColor: isDark ? "rgba(100, 140, 220, 0.2)" : "rgba(0, 0, 0, 0.08)",
      textStyle: { color: isDark ? "#e2e8f4" : "#0f172a", fontSize: 12 },
      valueFormatter: (v: number | null) => (v === null || v === undefined ? "–" : `${v.toFixed(0)}${unit}`),
    },
    grid: { left: 48, right: 16, top: 16, bottom: 28 },
    xAxis: { type: "category", data: sessions.map((s) => formatDay(s.recorded_at.slice(0, 10))), axisLabel: { ...axisLabel, hideOverlap: true }, axisLine: { lineStyle: { color: gridLine } } },
    yAxis: { type: "value", axisLabel, splitLine: { lineStyle: { color: gridLine } } },
    series: [{ name, type: "bar", barMaxWidth: 48, itemStyle: { color: "#06b6d4", borderRadius: [4, 4, 0, 0] }, data: sessions.map((s) => metricValue(s, metric, distanceUnit)) }],
  };
}
