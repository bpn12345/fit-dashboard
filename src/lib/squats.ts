import type { ReviewedSession, SessionsStatus } from "./sessions";
import { fromKg, toKg } from "./weight";
import type { DistanceUnit } from "./units";

export { runMetersBefore, trackerLink } from "./sessions";

export type SquatSession = ReviewedSession & {
  weight_lb: number;
  weight_status: string;
  depth: string | null;
  safety_arms: string | null;
  footwear: string | null;
  avg_lean_bottom_deg: number | null;
  avg_extra_lean_deg: number | null;
};

export type SquatStatus = SessionsStatus<SquatSession>;

export const SQUAT_METRICS = ["weight_lb", "avg_lean_bottom_deg", "avg_extra_lean_deg"] as const;
export type SquatMetric = (typeof SQUAT_METRICS)[number];

export const fromLb = (lb: number, unit: DistanceUnit) => fromKg(toKg(lb, "mi"), unit);

export function metricValue(session: SquatSession, metric: SquatMetric, unit: DistanceUnit): number | null {
  const value = session[metric];
  return value !== null && metric === "weight_lb" ? fromLb(value, unit) : value;
}
