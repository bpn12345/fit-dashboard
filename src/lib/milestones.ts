// Time ranges and small helpers for the Best Run Milestones panel.

/** The distances the panel always shows, in display order. */
export const MILESTONE_KEYS = ["5k", "1mi", "10k", "10mi"] as const;

export type MilestoneRange =
  | { preset: "all" | "ytd" | "12m" | "6m" | "90d" | "30d" }
  | { preset: "year"; year: number }
  | { preset: "custom"; from: string; to: string };

export type DateBounds = { from?: string; to?: string };

export type Milestone = {
  key: string;
  distance_m: number;
  best: MilestoneEffort | null;
  attempts: number;
  all_time_best: MilestoneEffort | null;
};

export type MilestoneEffort = {
  activity_id: number;
  date: string;
  duration_s: number;
  pace_s_per_km: number;
  start_offset_s: number;
  end_offset_s: number;
};

const iso = (d: Date) =>
  `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;

function addDays(d: Date, days: number): Date {
  return new Date(d.getFullYear(), d.getMonth(), d.getDate() + days);
}

/** Same day `months` earlier, clamped to that month's last day (31 Mar - 1 month = 28/29 Feb). */
function monthsBack(d: Date, months: number): Date {
  const first = new Date(d.getFullYear(), d.getMonth() - months, 1);
  const lastDay = new Date(first.getFullYear(), first.getMonth() + 1, 0).getDate();
  return new Date(first.getFullYear(), first.getMonth(), Math.min(d.getDate(), lastDay));
}

/** Inclusive YYYY-MM-DD bounds for a range, relative to `today` (local date). */
export function rangeFor(range: MilestoneRange, today: Date): DateBounds {
  const to = iso(today);
  switch (range.preset) {
    case "all":
      return {};
    case "ytd":
      return { from: `${today.getFullYear()}-01-01`, to };
    case "30d":
      return { from: iso(addDays(today, -29)), to };
    case "90d":
      return { from: iso(addDays(today, -89)), to };
    case "6m":
      return { from: iso(addDays(monthsBack(today, 6), 1)), to };
    case "12m":
      return { from: iso(addDays(monthsBack(today, 12), 1)), to };
    case "year":
      return { from: `${range.year}-01-01`, to: `${range.year}-12-31` };
    case "custom": {
      const out: DateBounds = {};
      if (range.from) out.from = range.from;
      if (range.to) out.to = range.to;
      return out;
    }
  }
}

/** Years that have at least one run, newest first, for the year chips. */
export function yearsWithRuns(activities: { sport: string; start_ts_utc: string }[]): number[] {
  const years = new Set<number>();
  for (const a of activities) {
    if (!a.sport.toLowerCase().includes("run")) continue;
    const year = Number(a.start_ts_utc.slice(0, 4));
    if (Number.isFinite(year)) years.add(year);
  }
  return [...years].sort((a, b) => b - a);
}

/** Seconds the range's best is slower than the all-time PR (0 = it is the PR); null if either is missing. */
export function deltaToPr(
  best: { activity_id: number; duration_s: number } | null,
  pr: { activity_id: number; duration_s: number } | null,
): number | null {
  if (!best || !pr) return null;
  if (best.activity_id === pr.activity_id) return 0;
  return Math.max(0, Math.round(best.duration_s - pr.duration_s));
}

const SIMPLE = new Set(["all", "ytd", "12m", "6m", "90d", "30d"]);
const DAY = /^\d{4}-\d{2}-\d{2}$/;

/** The range saved in localStorage, or all time if missing or invalid. */
export function parseStoredRange(stored: string | null): MilestoneRange {
  try {
    const v = JSON.parse(stored ?? "null");
    if (v && SIMPLE.has(v.preset)) return { preset: v.preset };
    if (v?.preset === "year" && Number.isInteger(v.year)) return { preset: "year", year: v.year };
    if (v?.preset === "custom" && typeof v.from === "string" && typeof v.to === "string"
      && (v.from === "" || DAY.test(v.from)) && (v.to === "" || DAY.test(v.to))) {
      return { preset: "custom", from: v.from, to: v.to };
    }
  } catch {
    // fall through to the default
  }
  return { preset: "all" };
}
