// Types and pure helpers for the Ask panel. Kept free of React so they can be unit-tested.
import { METERS_PER_MILE, type DistanceUnit } from "./units";

export type AskRow = {
  activity_id: number;
  date: string;
  sport: string;
  distance_km: number | null;
  duration_s: number | null;
  avg_pace_s_per_km: number | null;
  avg_heart_rate: number | null;
  elevation_gain_m: number | null;
  effort?: string;
  effort_duration_s?: number;
  effort_pace_s_per_km?: number;
  effort_start_offset_s?: number;
  effort_end_offset_s?: number;
};

export type TotalsRow = { period: string; value: number; unit: string; activities: number };

export type ToolOutput =
  | { kind: "efforts" | "activities"; rows: AskRow[]; total_matches: number }
  | { kind: "totals"; rows: TotalsRow[]; total_matches: number };

export type Turn = { question: string; answer: string };

export type AskAnswer = { answer: string; result: ToolOutput | null; tool_calls: number; model: string };

export type AiStatus = { key_source: "environment" | "settings" | "none"; model: string };

export type Chip = { id: string; tool: string; input: Record<string, unknown> };

const MAX_TURNS = 3;
const KM_PER_MILE = METERS_PER_MILE / 1000;

/** YYYY-MM-DD from local date parts (never toISOString, which shifts to UTC). */
export function localDate(d: Date): string {
  const p = (n: number) => String(n).padStart(2, "0");
  return `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())}`;
}

/** Parses YYYY-MM-DD as a local calendar day. */
function parseDay(s: string): Date {
  const [y, m, d] = s.split("-").map(Number);
  return new Date(y, m - 1, d);
}

export function formatDuration(seconds: number): string {
  const total = Math.round(seconds);
  const h = Math.floor(total / 3600);
  const m = Math.floor((total % 3600) / 60);
  const s = total % 60;
  const ss = String(s).padStart(2, "0");
  return h > 0 ? `${h}:${String(m).padStart(2, "0")}:${ss}` : `${m}:${ss}`;
}

export function formatPace(secondsPerKm: number, unit: DistanceUnit): string {
  const perUnit = unit === "mi" ? secondsPerKm * KM_PER_MILE : secondsPerKm;
  return `${formatDuration(perUnit)} /${unit}`;
}

export function formatDistance(km: number, unit: DistanceUnit): string {
  const value = unit === "mi" ? km / KM_PER_MILE : km;
  return `${value.toFixed(1)} ${unit}`;
}

/** Suggested questions. Each runs its query tool directly, with no AI call. */
export function chips(today: Date): Chip[] {
  const yearStart = localDate(new Date(today.getFullYear(), 0, 1));
  const monthStart = localDate(new Date(today.getFullYear(), today.getMonth(), 1));
  const run = { sport: "running" };
  return [
    { id: "fastest5k", tool: "best_effort", input: { ...run, distance: "5k", limit: 5 } },
    { id: "fastest10k", tool: "best_effort", input: { ...run, distance: "10k", limit: 5 } },
    { id: "longestRun", tool: "rank_activities", input: { ...run, metric: "distance", order: "desc", limit: 5 } },
    { id: "topLongestThisYear", tool: "rank_activities", input: { ...run, metric: "distance", order: "desc", date_from: yearStart, limit: 5 } },
    { id: "kmPerMonthThisYear", tool: "totals_by_period", input: { ...run, metric: "distance", period: "month", date_from: yearStart } },
    { id: "runsThisMonth", tool: "list_activities", input: { ...run, date_from: monthStart, date_to: localDate(today), limit: 50 } },
  ];
}

export function activityIds(result: ToolOutput | null): number[] {
  if (!result || result.kind === "totals") return [];
  return [...new Set(result.rows.map((r) => r.activity_id))];
}

/** Sidebar filters that cover every activity in a result: shared sport, and its date span. */
export function listFilters(result: ToolOutput): { sport?: string; dateFrom?: Date; dateTo?: Date } {
  if (result.kind === "totals" || result.rows.length === 0) return {};
  const dates = result.rows.map((r) => r.date).sort();
  const sports = new Set(result.rows.map((r) => r.sport));
  return {
    sport: sports.size === 1 ? [...sports][0] : undefined,
    dateFrom: parseDay(dates[0]),
    dateTo: parseDay(dates[dates.length - 1]),
  };
}

/** Chart zoom (percent of the activity) that frames a best-effort stretch. */
export function zoomForEffort(startS: number, endS: number, totalS: number): { start: number; end: number } | null {
  if (!(totalS > 0)) return null;
  const pct = (s: number) => Math.round(Math.min(100, Math.max(0, (s / totalS) * 100)) * 10) / 10;
  return { start: pct(startS), end: pct(endS) };
}

export function pushTurn(history: Turn[], turn: Turn): Turn[] {
  return [...history, turn].slice(-MAX_TURNS);
}

const MONTHS = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

/** "14 Feb 2026" from YYYY-MM-DD, without time-zone shifts. */
export function formatDay(s: string): string {
  const d = parseDay(s);
  return `${d.getDate()} ${MONTHS[d.getMonth()]} ${d.getFullYear()}`;
}

/** One-sentence answer for a chip, built locally from the tool result (no AI). */
export function chipSentence(result: ToolOutput, unit: DistanceUnit): string {
  if (result.rows.length === 0) return "No matching activities.";
  if (result.kind === "totals") {
    const sum = result.rows.reduce((s, r) => s + r.value, 0);
    const label = result.rows[0].unit;
    const value = label === "km" ? formatDistance(sum, unit) : `${Math.round(sum * 10) / 10} ${label}`;
    const n = result.rows.length;
    return `${value} in total across ${n} ${n === 1 ? "period" : "periods"} (${result.total_matches} activities).`;
  }
  const top = result.rows[0];
  if (result.kind === "efforts" && top.effort_duration_s != null && top.effort_pace_s_per_km != null) {
    return `Fastest ${top.effort}: ${formatDuration(top.effort_duration_s)} (${formatPace(top.effort_pace_s_per_km, unit)}) on ${formatDay(top.date)}, out of ${result.total_matches} activities.`;
  }
  const dist = top.distance_km != null ? formatDistance(top.distance_km, unit) : "";
  return `Top result: ${dist} on ${formatDay(top.date)}, out of ${result.total_matches} matching activities.`;
}
