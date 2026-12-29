import { api } from "../lib/api";
import { useTranslation } from "../lib/i18n";
import { formatSets, joinNotes } from "../lib/sessions";
import { fromLb } from "../lib/squats";
import type { StrengthSession } from "../lib/strength";
import type { DistanceUnit } from "../lib/units";
import { massLabel } from "../lib/weight";
import { SessionsPanel } from "./SessionsPanel";

/** Sets of every lift without its own panel, one exercise at a time. */
export function StrengthPanel({ distanceUnit, theme }: { distanceUnit: DistanceUnit; theme: "light" | "dark" }) {
  const { t } = useTranslation();
  const mass = massLabel(distanceUnit);
  const loadText = (sets: StrengthSession[]) => formatSets(sets, (reps, s) =>
    s.weight_lb ? `${Math.round(fromLb(s.weight_lb, distanceUnit))} ${mass} × ${reps}` : t("pullUps.count", { count: reps }));

  return (
    <SessionsPanel<StrengthSession>
      id="strength"
      title={t("strength.title")}
      empty={t("strength.empty")}
      load={api.strengthStatus}
      save={api.setStrengthSource}
      headline={loadText}
      theme={theme}
      group={{ label: t("strength.exercise"), of: (s) => s.exercise }}
      metrics={[
        { key: "weight_lb", label: t("squats.metric.weight_lb"), unit: ` ${mass}`, value: (s) => fromLb(s.weight_lb, distanceUnit) },
        { key: "reps", label: t("pullUps.metric.reps"), unit: "", value: (s) => s.reps },
      ]}
      columns={[
        { label: t("squats.load"), numeric: true, cell: loadText },
        { label: t("strength.notes"), cell: (sets) => joinNotes(sets.map((s) => s.verdict)) ?? "–" },
      ]}
    />
  );
}
