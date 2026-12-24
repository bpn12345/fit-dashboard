import { useCallback, useEffect, useMemo, useState, type FormEvent } from "react";
import ReactECharts from "echarts-for-react";
import { api, apiErrorMessage } from "../lib/api";
import { formatDay } from "../lib/ask";
import { useTranslation } from "../lib/i18n";
import type { DistanceUnit } from "../lib/units";
import {
  fromKg, isMorningReading, massLabel, runTimes, toKg, weightTrend, WEIGHT_METRICS,
  type WeightMetric, type WeightReading, type WeightReview, type WeightStatus,
} from "../lib/weight";
import type { Activity } from "../types";

/** Morning weight, body fat and muscle from Renpho reports in an iCloud link or a folder. */
export function WeightPanel({ activities, distanceUnit, theme }: {
  activities: Activity[];
  distanceUnit: DistanceUnit;
  theme: "light" | "dark";
}) {
  const { t } = useTranslation();
  const [status, setStatus] = useState<WeightStatus | null>(null);
  const [metric, setMetric] = useState<WeightMetric>("weight_kg");
  const [editing, setEditing] = useState(false);
  const [source, setSource] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const fallback = t("weight.requestFailed");
  const running = !!status?.progress?.running;

  const load = useCallback(async () => {
    try {
      setStatus(await api.weightStatus());
    } catch (e) {
      setError(apiErrorMessage(e, fallback));
    }
  }, [fallback]);

  useEffect(() => { void load(); }, [load]);
  useEffect(() => {
    if (!running) return;
    const timer = setInterval(() => void load(), 1000);
    return () => clearInterval(timer);
  }, [running, load]);

  /** Runs one request at a time, then shows the new state. Returns whether it worked. */
  async function act(request: () => Promise<void>): Promise<boolean> {
    setBusy(true);
    setError(null);
    try {
      await request();
      return true;
    } catch (e) {
      setError(apiErrorMessage(e, fallback));
      return false;
    } finally {
      await load();
      setBusy(false);
    }
  }

  async function saveSource(value: string | null) {
    const saved = await act(async () => {
      await api.setWeightSource(value);
      if (value) await api.startWeightSync();
    });
    if (saved) {
      setSource("");
      setEditing(false);
    }
  }

  const morning = useMemo(() => {
    const runs = runTimes(activities);
    return (status?.readings ?? []).filter((r) => isMorningReading(r.test_time, runs));
  }, [status?.readings, activities]);
  const trend = useMemo(() => weightTrend(morning, metric, distanceUnit), [morning, metric, distanceUnit]);

  const unit = metric === "body_fat_pct" ? "%" : massLabel(distanceUnit);
  const show = (value: number) => `${value.toFixed(1)} ${unit}`;
  const latest = trend[trend.length - 1];
  const progress = status?.progress;
  const total = status?.readings.length ?? 0;
  const formOpen = editing || (!!status && !status.source);

  return (
    <section className="panel weight-panel" aria-labelledby="weight-title">
      <div className="milestones-head">
        <h3 id="weight-title">{t("weight.title")}</h3>
        <div className="milestones-range">
          {total > 0 && (
            <div className="milestones-range" role="group" aria-label={t("weight.measurement")}>
              {WEIGHT_METRICS.map((m) => (
                <button key={m} type="button" className={`ask-chip${metric === m ? " active" : ""}`}
                  aria-pressed={metric === m} onClick={() => setMetric(m)}>
                  {t(`weight.metric.${m}`)}
                </button>
              ))}
            </div>
          )}
          {status?.source && (
            <button type="button" className="btn-primary" disabled={busy || running} onClick={() => void act(api.startWeightSync)}>
              {running ? t("sidebar.syncInProgress") : t("sidebar.sync")}
            </button>
          )}
        </div>
      </div>

      {error && <p className="garmin-error" role="alert">{error}</p>}
      <div role="status" className="small weight-status">
        {running && <p>{progress?.total ? t("weight.reading", { done: progress.processed, total: progress.total }) : t("weight.checking")}</p>}
        {!running && !!progress?.added && <p>{t("weight.added", { count: progress.added })}</p>}
        {!running && progress?.total === 0 && progress.errors.length === 0 && <p>{t("weight.nothingNew")}</p>}
      </div>
      {!running && !!progress?.errors.length && (
        <ul className="garmin-error weight-errors" role="alert">{progress.errors.map((e, i) => <li key={i}>{e}</li>)}</ul>
      )}

      {!running && !!progress?.review.length && (
        <div className="weight-review">
          <strong>{t("weight.reviewTitle")}</strong>
          {progress.review.map((r) => (
            <ReviewForm key={r.key} review={r} distanceUnit={distanceUnit} disabled={busy}
              onResolve={(reading) => void act(() => api.resolveWeightReview(r.key, reading))} />
          ))}
        </div>
      )}

      {latest && (
        <>
          <div className="weight-headline">
            <span className="weight-average">{show(latest.average)}</span>
            <span className="small">{t("weight.average")}</span>
            <span className="small">{t("weight.latest", { value: show(latest.value), date: formatDay(latest.time.slice(0, 10)) })}</span>
          </div>
          <ReactECharts notMerge style={{ height: 240, width: "100%" }}
            option={chartOption(trend, unit, theme === "dark", t("weight.morningReading"), t("weight.average"))} />
        </>
      )}
      {total > 0 && <p className="small">{t("weight.used", { used: morning.length, total })}</p>}

      {formOpen ? (
        <form className="garmin-key-form" onSubmit={(e) => {
          e.preventDefault();
          if (source.trim()) void saveSource(source.trim());
        }}>
          {!status?.source && total === 0 && <p>{t("weight.empty")}</p>}
          <label className="small" htmlFor="weight-source">{t("weight.sourceLabel")}</label>
          <div className="garmin-key-row">
            <input id="weight-source" type="text" value={source} onChange={(e) => setSource(e.target.value)}
              placeholder="https://www.icloud.com/iclouddrive/…" autoComplete="off" spellCheck={false}
              disabled={busy || running} aria-describedby="weight-source-hint" />
            <button className="btn-primary" type="submit" disabled={busy || running || !source.trim()}>
              {busy ? t("weight.checking") : t("weight.saveAndSync")}
            </button>
          </div>
          <p className="small" id="weight-source-hint">{t("weight.sourceHint")}</p>
          {status?.source && (
            <div className="garmin-actions">
              <button type="button" className="btn-secondary" disabled={busy || running} onClick={() => void saveSource(null)}>{t("weight.disconnect")}</button>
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

function ReviewForm({ review, distanceUnit, disabled, onResolve }: {
  review: WeightReview;
  distanceUnit: DistanceUnit;
  disabled: boolean;
  onResolve: (reading: WeightReading | null) => void;
}) {
  const { t } = useTranslation();
  const { draft } = review;
  const mass = (kg: number | null) => (kg === null ? "" : fromKg(kg, distanceUnit).toFixed(1));
  const unit = massLabel(distanceUnit);

  function submit(e: FormEvent<HTMLFormElement>) {
    e.preventDefault();
    const form = new FormData(e.currentTarget);
    const value = (name: string) => (form.get(name) ? Number(form.get(name)) : null);
    const muscle = value("muscle");
    const time = String(form.get("time"));
    onResolve({
      test_time: time.length === 16 ? `${time}:00` : time, // browsers drop zero seconds
      weight_kg: toKg(value("weight") ?? 0, distanceUnit),
      body_fat_pct: value("fat"),
      skeletal_muscle_kg: muscle === null ? null : toKg(muscle, distanceUnit),
    });
  }

  return (
    <form className="weight-review-row" onSubmit={submit} aria-label={review.file_name}>
      <p><strong>{review.file_name}</strong> <span className="small">{t(`weight.reason.${review.reason}`)}</span></p>
      <div className="milestones-custom">
        <label className="small">{t("weight.time")}
          <input name="time" type="datetime-local" step={1} required defaultValue={draft.test_time ?? ""} />
        </label>
        <label className="small">{t("weight.metric.weight_kg")} ({unit})
          <input name="weight" type="number" step="any" min={0} required defaultValue={mass(draft.weight_kg)} />
        </label>
        <label className="small">{t("weight.metric.body_fat_pct")} (%)
          <input name="fat" type="number" step="any" min={0} defaultValue={draft.body_fat_pct ?? ""} />
        </label>
        <label className="small">{t("weight.metric.skeletal_muscle_kg")} ({unit})
          <input name="muscle" type="number" step="any" min={0} defaultValue={mass(draft.skeletal_muscle_kg)} />
        </label>
      </div>
      <div className="garmin-actions">
        <button type="submit" className="btn-primary" disabled={disabled}>{t("sidebar.save")}</button>
        <button type="button" className="btn-secondary" disabled={disabled} onClick={() => onResolve(null)}>{t("weight.skip")}</button>
      </div>
    </form>
  );
}

function chartOption(trend: ReturnType<typeof weightTrend>, unit: string, isDark: boolean, readingName: string, averageName: string) {
  const axisColor = isDark ? "#8899b8" : "#64748b";
  const gridLine = isDark ? "rgba(100, 140, 220, 0.08)" : "rgba(0, 0, 0, 0.06)";
  const axisLabel = { color: axisColor, fontSize: 11 };
  return {
    aria: { enabled: true },
    tooltip: {
      trigger: "axis",
      backgroundColor: isDark ? "rgba(14, 22, 45, 0.95)" : "rgba(255, 255, 255, 0.95)",
      borderColor: isDark ? "rgba(100, 140, 220, 0.2)" : "rgba(0, 0, 0, 0.08)",
      textStyle: { color: isDark ? "#e2e8f4" : "#0f172a", fontSize: 12 },
      valueFormatter: (v: number) => `${v.toFixed(1)} ${unit}`,
    },
    legend: { textStyle: { color: axisColor, fontSize: 12 }, top: 0 },
    grid: { left: 48, right: 16, top: 36, bottom: 28 },
    xAxis: { type: "time", axisLabel: { ...axisLabel, hideOverlap: true, formatter: "{d} {MMM}" }, axisLine: { lineStyle: { color: gridLine } }, splitLine: { show: false } },
    yAxis: { type: "value", scale: true, axisLabel, splitLine: { lineStyle: { color: gridLine } } },
    series: [
      { name: readingName, type: "scatter", symbolSize: 7, itemStyle: { color: "#f59e0b" }, data: trend.map((p) => [p.time, p.value]) },
      { name: averageName, type: "line", showSymbol: trend.length === 1, lineStyle: { width: 2.5 }, itemStyle: { color: "#06b6d4" }, data: trend.map((p) => [p.time, p.average]) },
    ],
  };
}
