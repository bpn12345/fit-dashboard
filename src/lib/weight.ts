import type { Activity } from "../types";
import { parseUtcDate } from "./time";
import type { DistanceUnit } from "./units";

export type WeightReading = {
  /** Local time printed on the report, `YYYY-MM-DDTHH:MM:SS`. */
  test_time: string;
  weight_kg: number;
  body_fat_pct: number | null;
  skeletal_muscle_kg: number | null;
};

export type WeightReview = {
  key: string;
  file_name: string;
  reason: "missing" | "suspicious" | "unsupported";
  draft: { [K in keyof WeightReading]: WeightReading[K] | null };
};

export type WeightProgress = {
  running: boolean;
  processed: number;
  total: number;
  added: number;
  review: WeightReview[];
  errors: string[];
};

export type WeightStatus = {
  source: string | null;
  readings: WeightReading[];
  progress: WeightProgress | null;
};

export const WEIGHT_METRICS = ["weight_kg", "body_fat_pct", "skeletal_muscle_kg"] as const;
export type WeightMetric = (typeof WEIGHT_METRICS)[number];

const KG_PER_LB = 0.45359237;
const HOUR = 3_600_000;

export const massLabel = (unit: DistanceUnit) => (unit === "mi" ? "lb" : "kg");
export const fromKg = (kg: number, unit: DistanceUnit) => (unit === "mi" ? kg / KG_PER_LB : kg);
export const toKg = (value: number, unit: DistanceUnit) => (unit === "mi" ? value * KG_PER_LB : value);

export type Run = { start: number; end: number };

export function runTimes(activities: Activity[]): Run[] {
  return activities
    .filter((a) => a.sport?.toLowerCase().includes("run"))
    .map((a) => ({ start: parseUtcDate(a.start_ts_utc).getTime(), end: parseUtcDate(a.end_ts_utc).getTime() }))
    .filter((r) => Number.isFinite(r.start) && Number.isFinite(r.end));
}

/**
 * Only morning readings away from runs are comparable: food, fluid and exercise shift the scale's
 * numbers. Before 11:00, no run earlier that day or in the last 6 hours, none in the next 4 hours.
 */
export function isMorningReading(testTime: string, runs: Run[]): boolean {
  const time = new Date(testTime);
  if (time.getHours() >= 11) return false;
  const t = time.getTime();
  return !runs.some((r) => (t <= r.start
    ? r.start - t <= 4 * HOUR
    : t - r.end <= 6 * HOUR || new Date(r.start).toDateString() === time.toDateString()));
}

export type TrendPoint = { time: string; value: number; average: number };

const dayNumber = (s: string) => Date.parse(`${s.slice(0, 10)}T00:00:00Z`) / (24 * HOUR);

/** Each reading of `metric` with the average of the 7 days ending on it. Expects oldest first. */
export function weightTrend(readings: WeightReading[], metric: WeightMetric, unit: DistanceUnit): TrendPoint[] {
  const points = readings.flatMap((r) => {
    const value = r[metric];
    return value === null ? [] : [{ time: r.test_time, value: metric === "body_fat_pct" ? value : fromKg(value, unit) }];
  });
  return points.map((p, i) => {
    const week = points.slice(0, i + 1).filter((q) => dayNumber(p.time) - dayNumber(q.time) < 7);
    return { ...p, average: week.reduce((sum, q) => sum + q.value, 0) / week.length };
  });
}
