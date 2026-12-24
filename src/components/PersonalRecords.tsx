import { useEffect, useMemo, useState } from "react";
import { api } from "../lib/api";
import { formatDay, formatDistance, formatDuration, formatPace } from "../lib/ask";
import { useTranslation } from "../lib/i18n";
import { deltaToPr, parseStoredRange, rangeFor, yearsWithRuns, type DateBounds, type RecordRange } from "../lib/recordRange";
import { effortLabel, nextSort, progressionPoints, rankBadge, sortRanking, zoomForRunEffort, type EffortRow, type PersonalRecords, type RankedEffort, type RankingRow, type SortKey, type SortState } from "../lib/records";
import type { DistanceUnit } from "../lib/units";
import type { Activity, RecordPoint } from "../types";

type OpenEffort = (activity: Activity, effort: { startS: number; endS: number }) => void;

const STORAGE_KEY = "milestones.range"; // older name, kept so saved choices survive
const PRESETS = ["all", "ytd", "12m", "6m", "90d", "30d"] as const;

/** Overview panel: best times per distance in a time range, how each record improved, and every run ranked. */
export function PersonalRecordsPanel({ activities, distanceUnit, onOpen, onOpenActivity }: {
  activities: Activity[];
  distanceUnit: DistanceUnit;
  onOpen: OpenEffort;
  onOpenActivity: (activity: Activity) => void;
}) {
  const { t } = useTranslation();
  const [range, setRange] = useState<RecordRange>(() => parseStoredRange(localStorage.getItem(STORAGE_KEY)));
  const [records, setRecords] = useState<{ allTime: PersonalRecords; inRange: PersonalRecords } | null>(null);
  const [failed, setFailed] = useState(false);
  const [selected, setSelected] = useState("5k");
  const [rankingOpen, setRankingOpen] = useState(false);
  const byId = useMemo(() => new Map(activities.map((a) => [a.id, a])), [activities]);
  const years = useMemo(() => yearsWithRuns(activities), [activities]);
  const bounds = rangeFor(range, new Date());
  const { from, to } = bounds;

  useEffect(() => {
    localStorage.setItem(STORAGE_KEY, JSON.stringify(range));
  }, [range]);

  // Reload when the range or the activity count changes (imports, deletes).
  useEffect(() => {
    let live = true;
    setFailed(false);
    const allTime = api.personalRecords("running");
    Promise.all([allTime, from || to ? api.personalRecords("running", { from, to }) : allTime])
      .then(([all, inRange]) => { if (live) setRecords({ allTime: all, inRange }); })
      .catch(() => { if (live) setFailed(true); });
    return () => { live = false; };
  }, [from, to, activities.length]);

  if (records && records.allTime.excluded.length === 0 && records.allTime.distances.every((d) => d.top.length === 0)) return null;

  const open = (e: EffortRow) => {
    const a = byId.get(e.activity_id);
    if (a) onOpen(a, { startS: e.start_offset_s, endS: e.end_offset_s });
  };
  const chooseRange = (value: string) => {
    const preset = PRESETS.find((p) => p === value);
    if (preset) setRange({ preset });
    else if (value === "custom") setRange({ preset: "custom", from: from ?? "", to: to ?? "" });
    else setRange({ preset: "year", year: Number(value) });
  };

  const custom = range.preset === "custom" ? range : null;
  const current = records?.inRange.distances.find((d) => d.key === selected);
  const allTime = records?.allTime.distances.find((d) => d.key === selected);
  const best = current?.top[0];
  const pr = allTime?.top[0];
  const delta = deltaToPr(best ?? null, pr ?? null);

  return (
    <section className="panel records-panel" aria-labelledby="records-title">
      <div className="milestones-head">
        <h3 id="records-title">{t("records.title")}</h3>
        <label className="small">{t("records.range")}{" "}
          <select className="records-range" value={range.preset === "year" ? String(range.year) : range.preset} onChange={(e) => chooseRange(e.target.value)}>
            {PRESETS.map((p) => <option key={p} value={p}>{t(`records.preset.${p}`)}</option>)}
            {years.map((y) => <option key={y} value={y}>{y}</option>)}
            <option value="custom">{t("records.preset.custom")}</option>
          </select>
        </label>
      </div>
      {custom && (
        <div className="milestones-custom">
          <label className="small">{t("records.from")}
            <input type="date" value={custom.from} max={custom.to || undefined}
              onChange={(e) => setRange({ ...custom, from: e.target.value })} />
          </label>
          <label className="small">{t("records.to")}
            <input type="date" value={custom.to} min={custom.from || undefined}
              onChange={(e) => setRange({ ...custom, to: e.target.value })} />
          </label>
        </div>
      )}

      {failed && <p className="small" role="alert">{t("records.failed")}</p>}
      {!records ? !failed && <p className="small">{t("records.loading")}</p> : (
        <>
          <div className="run-efforts records-distances" role="group" aria-label={t("records.rankingChoose")}>
            {records.inRange.distances.map((d) => (
              <button key={d.key} type="button" className="run-effort" aria-pressed={d.key === selected} onClick={() => setSelected(d.key)}>
                <span className="run-effort-label">{effortLabel(d.key)}</span>
                <span className="run-effort-time">{d.top[0] ? formatDuration(d.top[0].duration_s) : "–"}</span>
              </button>
            ))}
          </div>

          <div className="records-detail-grid">
            {!current || !best ? <p className="small" role="status">{t("records.empty")}</p> : (
              <>
                <div role="status">
                  <strong className="small">{effortLabel(selected)}</strong>
                  <div className="records-best">{formatDuration(best.duration_s)}</div>
                  <div className="small">{formatPace(best.pace_s_per_km, distanceUnit)} · {formatDay(best.date)}</div>
                  {delta === 0 ? <span className="run-effort-badge inline rank-1">{t("records.pr")}</span>
                    : delta !== null && pr && <div className="small">{t("records.vsPr", { delta: formatDuration(delta), date: formatDay(pr.date) })}</div>}
                </div>
                <div>
                  <strong className="small">{t("records.top3", { count: current.attempts })}</strong>
                  <ol className="records-top">
                    {current.top.map((e) => (
                      <li key={e.activity_id}>
                        <button type="button" className="link-btn" onClick={() => open(e)}>
                          {formatDuration(e.duration_s)} · {formatDay(e.date)}
                        </button>
                      </li>
                    ))}
                  </ol>
                </div>
              </>
            )}
            {allTime && allTime.progression.length > 1 && <Progression rows={allTime.progression} />}
          </div>

          <details className="records-ranking" onToggle={(e) => setRankingOpen(e.currentTarget.open)}>
            <summary>{t("records.allRuns", { distance: effortLabel(selected) })}</summary>
            {rankingOpen && (
              <DistanceRanking
                distance={selected}
                bounds={bounds}
                distanceUnit={distanceUnit}
                nameOf={(id) => byId.get(id)?.activity_name ?? `#${id}`}
                onOpen={open}
                refreshKey={activities.length}
              />
            )}
          </details>
          {records.allTime.excluded.map((x) => {
            const a = byId.get(x.activity_id);
            return (
              <p key={x.activity_id} className="small records-excluded">
                {t("records.excluded", { date: formatDay(x.date), speed: (x.avg_speed_m_s * 3.6).toFixed(1) })}{" "}
                {a && <button type="button" className="link-btn" onClick={() => onOpenActivity(a)}>{t("records.checkIt")}</button>}
              </p>
            );
          })}
        </>
      )}
    </section>
  );
}

const PAGE = 20;

/** Every run in the range ranked by its best time at one distance; sortable by time, date or run length. */
function DistanceRanking({ distance, bounds, distanceUnit, nameOf, onOpen, refreshKey }: {
  distance: string;
  bounds: DateBounds;
  distanceUnit: DistanceUnit;
  nameOf: (activityId: number) => string;
  onOpen: (row: EffortRow) => void;
  refreshKey: number;
}) {
  const { t } = useTranslation();
  const { from, to } = bounds;
  const [rows, setRows] = useState<RankingRow[] | null>(null);
  const [sort, setSort] = useState<SortState>({ key: "time", dir: "asc" });
  const [showAll, setShowAll] = useState(false);

  useEffect(() => {
    let live = true;
    setRows(null); setShowAll(false);
    api.distanceRanking(distance, "running", { from, to }).then((r) => live && setRows(r)).catch(() => live && setRows([]));
    return () => { live = false; };
  }, [distance, refreshKey, from, to]);

  const sorted = rows ? sortRanking(rows, sort.key, sort.dir) : [];
  const visible = showAll ? sorted : sorted.slice(0, PAGE);
  const header = (k: SortKey, label: string) => (
    <th aria-sort={sort.key === k ? (sort.dir === "asc" ? "ascending" : "descending") : "none"}>
      <button type="button" className="records-sort" onClick={() => setSort((s) => nextSort(s, k))}>
        {label} <span aria-hidden="true">{sort.key === k ? (sort.dir === "asc" ? "▲" : "▼") : "↕"}</span>
      </button>
    </th>
  );

  return (
    <>
      {!rows ? <p className="small">{t("records.loading")}</p> : rows.length === 0 ? <p className="small">{t("records.empty")}</p> : (
        <div className="records-table-wrap">
          <table className="records-table">
            <thead>
              <tr>
                <th>#</th>
                {header("time", t("records.time"))}
                <th>{t("records.pace")}</th>
                {header("date", t("records.date"))}
                <th>{t("records.run")}</th>
                {header("length", t("records.runLength"))}
                <th><span className="visually-hidden">{t("records.actions")}</span></th>
              </tr>
            </thead>
            <tbody>
              {visible.map((r) => (
                <tr key={r.activity_id}>
                  <td className="num">{r.rank}{rankBadge(r.rank) && <span className={`run-effort-badge inline rank-${r.rank}`}>{rankBadge(r.rank, !!(from || to))}</span>}</td>
                  <td className="num">{formatDuration(r.duration_s)}</td>
                  <td className="num">{formatPace(r.pace_s_per_km, distanceUnit)}</td>
                  <td>{formatDay(r.date)}</td>
                  <td className="records-run-name">{nameOf(r.activity_id)}</td>
                  <td className="num">{formatDistance(r.activity_distance_m / 1000, distanceUnit)}</td>
                  <td><button type="button" className="btn-secondary records-open" onClick={() => onOpen(r)}>{t("ask.open")}</button></td>
                </tr>
              ))}
            </tbody>
          </table>
          {sorted.length > PAGE && (
            <button type="button" className="link-btn" onClick={() => setShowAll((v) => !v)}>
              {showAll ? t("records.showFewer") : t("records.showAll", { count: sorted.length })}
            </button>
          )}
        </div>
      )}
    </>
  );
}

function Progression({ rows }: { rows: EffortRow[] }) {
  const { t } = useTranslation();
  const W = 220, H = 56, PAD = 6;
  const pts = progressionPoints(rows, W - PAD * 2, H - PAD * 2).map(([x, y]) => [x + PAD, y + PAD]);
  const first = rows[0], last = rows[rows.length - 1];
  return (
    <div className="records-progression">
      <strong className="small">{t("records.progression")}</strong>
      <svg viewBox={`0 0 ${W} ${H}`} role="img"
        aria-label={t("records.progressionAria", { from: formatDuration(first.duration_s), to: formatDuration(last.duration_s), count: rows.length })}>
        {pts.length > 1 && <polyline points={pts.map((p) => p.join(",")).join(" ")} fill="none" stroke="var(--accent)" strokeWidth="2" />}
        {pts.map(([x, y], i) => <circle key={i} cx={x} cy={y} r="3" fill="var(--accent)" />)}
      </svg>
      <span className="small">{formatDay(first.date)} {formatDuration(first.duration_s)} → {formatDay(last.date)} {formatDuration(last.duration_s)}</span>
    </div>
  );
}

/** Individual view: this run's best efforts with their all-time rank; click to frame the stretch. */
export function RunBestEfforts({ activityId, records, distanceUnit, onZoom }: {
  activityId: number;
  records: RecordPoint[];
  distanceUnit: DistanceUnit;
  onZoom: (range: { start: number; end: number } | null) => void;
}) {
  const { t } = useTranslation();
  const [efforts, setEfforts] = useState<RankedEffort[] | null>(null);

  useEffect(() => {
    let live = true;
    setEfforts(null);
    api.activityEfforts(activityId).then((e) => live && setEfforts(e)).catch(() => live && setEfforts([]));
    return () => { live = false; };
  }, [activityId]);

  if (!efforts || efforts.length === 0) return null;
  return (
    <div className="panel run-efforts-panel">
      <h3>{t("records.runTitle")}</h3>
      <ul className="run-efforts">
        {efforts.map((e) => {
          const badge = rankBadge(e.rank);
          return (
            <li key={e.key}>
              <button type="button" className="run-effort" onClick={() => onZoom(zoomForRunEffort(e, records))}
                title={t("records.rankOf", { rank: e.rank, count: e.attempts })}>
                <span className="run-effort-label">{effortLabel(e.key)}</span>
                <span className="run-effort-time">{formatDuration(e.duration_s)}</span>
                <span className="small">{formatPace(e.pace_s_per_km, distanceUnit)}</span>
                {badge && <span className={`run-effort-badge rank-${e.rank}`}>{badge}</span>}
              </button>
            </li>
          );
        })}
      </ul>
      <p className="small">{t("records.runHint")}</p>
    </div>
  );
}
