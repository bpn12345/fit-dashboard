import { api } from "../lib/api";
import { useTranslation } from "../lib/i18n";
import { PULL_UP_METRICS, type PullUpSession } from "../lib/pullUps";
import { formatDegrees, formatSets, formatTempo, perSet, RUN_DAYS, runMetersBefore } from "../lib/sessions";
import { convertDistanceMeters, distanceLabel, type DistanceUnit } from "../lib/units";
import type { Activity } from "../types";
import { SessionsPanel } from "./SessionsPanel";

/** Pull-up sessions, from video reviews or logged without one, beside the running done just before each one. */
export function PullUpPanel({ activities, distanceUnit, theme }: {
  activities: Activity[];
  distanceUnit: DistanceUnit;
  theme: "light" | "dark";
}) {
  const { t } = useTranslation();
  const noVideo = (s: PullUpSession) => (s.clip ? "" : ` (${t("squats.noVideo")})`);

  return (
    <SessionsPanel<PullUpSession>
      id="pull-up"
      title={t("pullUps.title")}
      empty={t("pullUps.empty")}
      load={api.pullUpStatus}
      save={api.setPullUpSource}
      headline={(sets) => formatSets(sets, (reps, s) => t("pullUps.count", { count: reps }) + noVideo(s))}
      theme={theme}
      metrics={PULL_UP_METRICS.map(({ key, unit }) => ({ key, unit, label: t(`pullUps.metric.${key}`), value: (s) => s[key] }))}
      columns={[
        { label: t("pullUps.metric.reps"), numeric: true, cell: (sets) => formatSets(sets, (reps, s) => reps + noVideo(s)) },
        { label: t("pullUps.tempo"), numeric: true, cell: (sets) => perSet(sets, formatTempo) },
        { label: t("pullUps.setTime"), numeric: true, cell: (sets) => perSet(sets, (s) => (s.set_s === null ? "–" : `${s.set_s.toFixed(0)} s`)) },
        { label: t("pullUps.metric.avg_elbow_bottom_deg"), numeric: true, cell: (sets) => perSet(sets, (s) => formatDegrees(s.avg_elbow_bottom_deg)) },
        { label: t("squats.runsBefore", { days: RUN_DAYS }), numeric: true, cell: (sets) => perSet(sets, (s) => `${convertDistanceMeters(runMetersBefore(s, activities, RUN_DAYS), distanceUnit).toFixed(1)} ${distanceLabel(distanceUnit)}`) },
      ]}
    />
  );
}
