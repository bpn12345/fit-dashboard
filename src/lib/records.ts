// Types and pure helpers for the personal records panel and a run's best efforts.
import { zoomForEffort } from "./ask";

export type EffortRow = {
  activity_id: number;
  date: string;
  duration_s: number;
  pace_s_per_km: number;
  start_offset_s: number;
  end_offset_s: number;
};

export type DistanceRecord = {
  key: string;
  distance_m: number;
  top: EffortRow[];
  progression: EffortRow[];
  attempts: number;
};

export type ExcludedActivity = { activity_id: number; date: string; avg_speed_m_s: number };

export type PersonalRecords = { distances: DistanceRecord[]; excluded: ExcludedActivity[] };

export type RankedEffort = {
  key: string;
  distance_m: number;
  duration_s: number;
  pace_s_per_km: number;
  start_offset_s: number;
  end_offset_s: number;
  rank: number;
  attempts: number;
};

const LABELS: Record<string, string> = {
  "400m": "400 m",
  "1k": "1 km",
  "1mi": "1 mile",
  "5k": "5 km",
  "10k": "10 km",
  "15k": "15 km",
  "10mi": "10 miles",
  half: "Half marathon",
  marathon: "Marathon",
};

export function effortLabel(key: string): string {
  return LABELS[key] ?? key;
}

export function rankBadge(rank: number): string | null {
  return rank === 1 ? "PR" : rank === 2 ? "2nd" : rank === 3 ? "3rd" : null;
}

/** Points for a small progression chart: x by date, y by time with faster (lower) at the top. */
export function progressionPoints(rows: { date: string; duration_s: number }[], width: number, height: number): [number, number][] {
  if (rows.length === 0) return [];
  if (rows.length === 1) return [[width / 2, height / 2]];
  const xs = rows.map((r) => Date.parse(`${r.date}T00:00:00Z`));
  const ys = rows.map((r) => r.duration_s);
  const [x0, x1] = [Math.min(...xs), Math.max(...xs)];
  const [y0, y1] = [Math.min(...ys), Math.max(...ys)];
  const sx = (x: number) => (x1 === x0 ? width / 2 : ((x - x0) / (x1 - x0)) * width);
  const sy = (y: number) => (y1 === y0 ? height / 2 : ((y - y0) / (y1 - y0)) * height);
  return rows.map((r, i) => [Math.round(sx(xs[i]) * 10) / 10, Math.round(sy(ys[i]) * 10) / 10]);
}

/** Chart zoom for one of the open run's efforts, from its loaded records. */
export function zoomForRunEffort(e: { start_offset_s: number; end_offset_s: number }, records: { timestamp_ms: number }[]) {
  if (records.length < 2) return null;
  const totalS = (records[records.length - 1].timestamp_ms - records[0].timestamp_ms) / 1000;
  return zoomForEffort(e.start_offset_s, e.end_offset_s, totalS);
}
