import { useEffect, useMemo, useState } from "react";
import { api } from "../lib/api";
import { formatDay, formatDuration, formatPace } from "../lib/ask";
import { useTranslation } from "../lib/i18n";
import { deltaToPr, MILESTONE_KEYS, parseStoredRange, rangeFor, yearsWithRuns, type Milestone, type MilestoneRange } from "../lib/milestones";
import { effortLabel } from "../lib/records";
import type { DistanceUnit } from "../lib/units";
import type { Activity } from "../types";
import { DistanceRanking } from "./PersonalRecords";

type OpenEffort = (activity: Activity, effort: { startS: number; endS: number }) => void;

const STORAGE_KEY = "milestones.range";
const PRESETS = ["all", "ytd", "12m", "6m", "90d", "30d"] as const;

/** Best 5k, mile, 10k and 10 miles within a chosen time range, next to the all-time PR. */
export function MilestonesPanel({ activities, distanceUnit, onOpen }: {
  activities: Activity[];
  distanceUnit: DistanceUnit;
  onOpen: OpenEffort;
}) {
  const { t } = useTranslation();
  const [range, setRange] = useState<MilestoneRange>(() => parseStoredRange(localStorage.getItem(STORAGE_KEY)));
  const [milestones, setMilestones] = useState<Milestone[] | null>(null);
  const [failed, setFailed] = useState(false);
  const [selected, setSelected] = useState<string>("5k");
  const byId = useMemo(() => new Map(activities.map((a) => [a.id, a])), [activities]);
  const years = useMemo(() => yearsWithRuns(activities), [activities]);
  const bounds = rangeFor(range, new Date());
  const { from, to } = bounds;

  useEffect(() => {
    localStorage.setItem(STORAGE_KEY, JSON.stringify(range));
  }, [range]);

  useEffect(() => {
    let live = true;
    setFailed(false);
    api.milestones("running", { from, to })
      .then((m) => { if (live) setMilestones(m); })
      .catch(() => { if (live) { setMilestones([]); setFailed(true); } });
    return () => { live = false; };
  }, [from, to, activities.length]);

  const open = (activityId: number, startS: number, endS: number) => {
    const a = byId.get(activityId);
    if (a) onOpen(a, { startS, endS });
  };

  const custom = range.preset === "custom" ? range : null;
  return (
    <div className="panel milestones-panel">
      <div className="milestones-head">
        <h3>{t("milestones.title")}</h3>
        <div className="milestones-range" role="group" aria-label={t("milestones.range")}>
          {PRESETS.map((p) => (
            <button key={p} type="button" className={`ask-chip${range.preset === p ? " active" : ""}`}
              aria-pressed={range.preset === p} onClick={() => setRange({ preset: p })}>
              {t(`milestones.preset.${p}`)}
            </button>
          ))}
          {years.length > 0 && (
            <select className={`milestones-year${range.preset === "year" ? " active" : ""}`} aria-label={t("milestones.year")}
              value={range.preset === "year" ? String(range.year) : ""}
              onChange={(e) => e.target.value && setRange({ preset: "year", year: Number(e.target.value) })}>
              <option value="">{t("milestones.year")}</option>
              {years.map((y) => <option key={y} value={y}>{y}</option>)}
            </select>
          )}
          <button type="button" className={`ask-chip${custom ? " active" : ""}`} aria-pressed={!!custom}
            onClick={() => setRange(custom ?? { preset: "custom", from: from ?? "", to: to ?? "" })}>
            {t("milestones.preset.custom")}
          </button>
        </div>
      </div>
      {custom && (
        <div className="milestones-custom">
          <label className="small">{t("milestones.from")}
            <input type="date" value={custom.from} max={custom.to || undefined}
              onChange={(e) => setRange({ ...custom, from: e.target.value })} />
          </label>
          <label className="small">{t("milestones.to")}
            <input type="date" value={custom.to} min={custom.from || undefined}
              onChange={(e) => setRange({ ...custom, to: e.target.value })} />
          </label>
        </div>
      )}
      <p className="small milestones-span" role="status">
        {from || to
          ? t("milestones.showing", { from: from ? formatDay(from) : t("milestones.start"), to: to ? formatDay(to) : t("milestones.today") })
          : t("milestones.showingAll")}
      </p>

      {failed && <p className="small" role="alert">{t("milestones.failed")}</p>}
      <div className="milestone-cards">
        {MILESTONE_KEYS.map((key) => {
          const m = milestones?.find((x) => x.key === key);
          const delta = m ? deltaToPr(m.best, m.all_time_best) : null;
          const isSelected = selected === key;
          return (
            <article key={key} className={`milestone-card${isSelected ? " selected" : ""}`} aria-labelledby={`milestone-${key}`}>
              <button type="button" id={`milestone-${key}`} className="milestone-name" aria-pressed={isSelected}
                title={t("milestones.rankThis")} onClick={() => setSelected(key)}>
                {effortLabel(key)}
              </button>
              {!milestones ? <p className="small">{t("records.loading")}</p> : !m?.best ? (
                <p className="small milestone-empty">{t("milestones.empty")}</p>
              ) : (
                <>
                  <div className="milestone-time">{formatDuration(m.best.duration_s)}</div>
                  <div className="small">{formatPace(m.best.pace_s_per_km, distanceUnit)} · {formatDay(m.best.date)}</div>
                  <div className="small milestone-meta">
                    {delta === 0 ? (
                      <span className="run-effort-badge inline rank-1">{t("milestones.pr")}</span>
                    ) : delta !== null && m.all_time_best ? (
                      <span>{t("milestones.vsPr", { delta: formatDuration(delta), date: formatDay(m.all_time_best.date) })}</span>
                    ) : null}
                    <span>{t(m.attempts === 1 ? "milestones.attempt" : "milestones.attempts", { count: m.attempts })}</span>
                  </div>
                  <button type="button" className="btn-secondary records-open"
                    onClick={() => m.best && open(m.best.activity_id, m.best.start_offset_s, m.best.end_offset_s)}>
                    {t("ask.open")}
                  </button>
                </>
              )}
            </article>
          );
        })}
      </div>

      <DistanceRanking
        id="milestones-ranking"
        title={t("milestones.rankingTitle")}
        keys={MILESTONE_KEYS}
        selected={selected}
        onSelect={setSelected}
        bounds={bounds}
        distanceUnit={distanceUnit}
        nameOf={(id) => byId.get(id)?.activity_name ?? `#${id}`}
        onOpen={(row) => open(row.activity_id, row.start_offset_s, row.end_offset_s)}
        refreshKey={activities.length}
      />
    </div>
  );
}
