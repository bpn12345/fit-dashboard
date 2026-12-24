import type { Activity } from "../types";
import { parseUtcDate } from "./time";
import { fromKg, toKg } from "./weight";
import type { DistanceUnit } from "./units";

export type SquatSession = {
  id: string;
  /** Local time with its offset. */
  recorded_at: string;
  clip: string;
  weight_lb: number;
  weight_status: string;
  reps: number;
  depth: string | null;
  safety_arms: string | null;
  footwear: string | null;
  verdict: string | null;
  fix: string | null;
  avg_down_s: number | null;
  avg_up_s: number | null;
  avg_lean_bottom_deg: number | null;
  avg_extra_lean_deg: number | null;
};

export type SquatStatus = {
  source: string | null;
  data: { generated_at: string; tracker_url: string | null; sessions: SquatSession[] } | null;
  error: string | null;
};

export const SQUAT_METRICS = ["weight_lb", "avg_lean_bottom_deg", "avg_extra_lean_deg"] as const;
export type SquatMetric = (typeof SQUAT_METRICS)[number];

const DAY = 24 * 3_600_000;

export const fromLb = (lb: number, unit: DistanceUnit) => fromKg(toKg(lb, "mi"), unit);

export function metricValue(session: SquatSession, metric: SquatMetric, unit: DistanceUnit): number | null {
  const value = session[metric];
  return value !== null && metric === "weight_lb" ? fromLb(value, unit) : value;
}

/** Meters run in the `days` before the session started, to see whether hard running shows in the squat. */
export function runMetersBefore(session: SquatSession, activities: Activity[], days: number): number {
  const end = Date.parse(session.recorded_at);
  return activities
    .filter((a) => a.sport?.toLowerCase().includes("run"))
    .filter((a) => {
      const start = parseUtcDate(a.start_ts_utc).getTime();
      return start < end && start >= end - days * DAY;
    })
    .reduce((sum, a) => sum + a.distance_m, 0);
}

/** The file is outside the app's control, so only link to the page it is meant to hold. */
export function trackerLink(url: string | null | undefined): string | null {
  return url?.startsWith("https://claude.ai/") ? url : null;
}
