import { Fragment, useEffect, useState } from "react";
import { api } from "../lib/api";
import { formatDay, formatDuration, formatPace } from "../lib/ask";
import { useTranslation } from "../lib/i18n";
import { effortLabel, progressionPoints, rankBadge, zoomForRunEffort, type EffortRow, type PersonalRecords, type RankedEffort } from "../lib/records";
import type { DistanceUnit } from "../lib/units";
import type { Activity, RecordPoint } from "../types";

type OpenEffort = (activity: Activity, effort: { startS: number; endS: number }) => void;

/** Overview panel: best time per distance, top 3 and how the record improved. */
export function PersonalRecordsPanel({ activities, distanceUnit, onOpen, onOpenActivity }: {
  activities: Activity[];
  distanceUnit: DistanceUnit;
  onOpen: OpenEffort;
  onOpenActivity: (activity: Activity) => void;
}) {
  const { t } = useTranslation();
  const [records, setRecords] = useState<PersonalRecords | null>(null);
  const [expanded, setExpanded] = useState<string | null>(null);
  const byId = new Map(activities.map((a) => [a.id, a]));

  // Reload when the activity count changes (imports, deletes).
  useEffect(() => {
    let live = true;
    api.personalRecords("running").then((r) => live && setRecords(r)).catch(() => live && setRecords({ distances: [], excluded: [] }));
    return () => { live = false; };
  }, [activities.length]);

  const rows = (records?.distances ?? []).filter((r) => r.top.length > 0);
  if (records && rows.length === 0) return null;

  const open = (e: EffortRow) => {
    const a = byId.get(e.activity_id);
    if (a) onOpen(a, { startS: e.start_offset_s, endS: e.end_offset_s });
  };

  return (
    <div className="panel records-panel">
      <h3>{t("records.title")}</h3>
      {!records ? <p className="small">{t("records.loading")}</p> : (
        <div className="records-table-wrap">
          <table className="records-table">
            <thead>
              <tr>
                <th>{t("records.distance")}</th>
                <th>{t("records.time")}</th>
                <th>{t("records.pace")}</th>
                <th>{t("records.date")}</th>
                <th><span className="visually-hidden">{t("records.actions")}</span></th>
              </tr>
            </thead>
            <tbody>
              {rows.map((r) => {
                const best = r.top[0];
                const isOpen = expanded === r.key;
                return (
                  <Fragment key={r.key}>
                    <tr>
                      <td>
                        <button type="button" className="records-expand" aria-expanded={isOpen}
                          onClick={() => setExpanded(isOpen ? null : r.key)}>
                          <span aria-hidden="true">{isOpen ? "▾" : "▸"}</span> {effortLabel(r.key)}
                        </button>
                      </td>
                      <td className="num">{formatDuration(best.duration_s)}</td>
                      <td className="num">{formatPace(best.pace_s_per_km, distanceUnit)}</td>
                      <td>{formatDay(best.date)}</td>
                      <td><button type="button" className="btn-secondary records-open" onClick={() => open(best)}>{t("ask.open")}</button></td>
                    </tr>
                    {isOpen && (
                      <tr className="records-detail">
                        <td colSpan={5}>
                          <div className="records-detail-grid">
                            <div>
                              <strong className="small">{t("records.top3", { count: r.attempts })}</strong>
                              <ol className="records-top">
                                {r.top.map((e) => (
                                  <li key={e.activity_id}>
                                    <button type="button" className="link-btn" onClick={() => open(e)}>
                                      {formatDuration(e.duration_s)} · {formatDay(e.date)}
                                    </button>
                                  </li>
                                ))}
                              </ol>
                            </div>
                            <Progression rows={r.progression} />
                          </div>
                        </td>
                      </tr>
                    )}
                  </Fragment>
                );
              })}
            </tbody>
          </table>
          {records.excluded.map((x) => {
            const a = byId.get(x.activity_id);
            return (
              <p key={x.activity_id} className="small records-excluded">
                {t("records.excluded", { date: formatDay(x.date), speed: (x.avg_speed_m_s * 3.6).toFixed(1) })}{" "}
                {a && <button type="button" className="link-btn" onClick={() => onOpenActivity(a)}>{t("records.checkIt")}</button>}
              </p>
            );
          })}
        </div>
      )}
    </div>
  );
}

function Progression({ rows }: { rows: EffortRow[] }) {
  const { t } = useTranslation();
  const W = 220, H = 56, PAD = 6;
  const pts = progressionPoints(rows, W - PAD * 2, H - PAD * 2).map(([x, y]) => [x + PAD, y + PAD]);
  const first = rows[0], last = rows[rows.length - 1];
  return (
    <div className="records-progression">
      <strong className="small">{t("records.progression", { count: rows.length })}</strong>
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
