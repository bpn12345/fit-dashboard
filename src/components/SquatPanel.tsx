import { api } from "../lib/api";
import { useTranslation } from "../lib/i18n";
import { formatDegrees, formatSets, formatTempo, perSet, RUN_DAYS, runMetersBefore } from "../lib/sessions";
import { metricValue, SQUAT_METRICS, type SquatSession } from "../lib/squats";
import { convertDistanceMeters, distanceLabel, type DistanceUnit } from "../lib/units";
import { massLabel } from "../lib/weight";
import type { Activity } from "../types";
import { SessionsPanel } from "./SessionsPanel";

/** Squat sessions, from video reviews or logged without one, beside the running done just before each one. */
export function SquatPanel({ activities, distanceUnit, theme }: {
  activities: Activity[];
  distanceUnit: DistanceUnit;
  theme: "light" | "dark";
}) {
  const { t } = useTranslation();
  const mass = massLabel(distanceUnit);
  const loadText = (sets: SquatSession[]) => formatSets(sets, (reps, s) =>
    `${Math.round(metricValue(s, "weight_lb", distanceUnit) ?? 0)} ${mass} × ${reps}${s.clip ? "" : ` (${t("squats.noVideo")})`}${s.weight_status === "Confirmed" ? "" : ` (${s.weight_status.toLowerCase()})`}`);

  return (
    <SessionsPanel<SquatSession>
      id="squat"
      title={t("squats.title")}
      empty={t("squats.empty")}
      load={api.squatStatus}
      save={api.setSquatSource}
      headline={loadText}
      theme={theme}
      metrics={SQUAT_METRICS.map((key) => ({
        key, label: t(`squats.metric.${key}`), unit: key === "weight_lb" ? ` ${mass}` : "°", value: (s) => metricValue(s, key, distanceUnit),
      }))}
      columns={[
        { label: t("squats.load"), numeric: true, cell: loadText },
        { label: t("squats.tempo"), numeric: true, cell: (sets) => perSet(sets, formatTempo) },
        { label: t("squats.metric.avg_lean_bottom_deg"), numeric: true, cell: (sets) => perSet(sets, (s) => formatDegrees(s.avg_lean_bottom_deg)) },
        { label: t("squats.metric.avg_extra_lean_deg"), numeric: true, cell: (sets) => perSet(sets, (s) => formatDegrees(s.avg_extra_lean_deg)) },
        { label: t("squats.runsBefore", { days: RUN_DAYS }), numeric: true, cell: (sets) => perSet(sets, (s) => `${convertDistanceMeters(runMetersBefore(s, activities, RUN_DAYS), distanceUnit).toFixed(1)} ${distanceLabel(distanceUnit)}`) },
        { label: t("squats.safetyArms"), cell: (sets) => perSet(sets, (s) => s.safety_arms ?? "–") },
      ]}
    />
  );
}
