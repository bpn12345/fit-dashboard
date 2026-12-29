import type { Activity } from "../types";
import { parseUtcDate } from "./time";

/** What every logged set has, whatever the exercise. */
export type LoggedSession = {
  id: string;
  /** Local time with its offset. */
  recorded_at: string;
  /** Empty when it was logged without a video. */
  clip: string;
  reps: number;
  verdict: string | null;
  fix: string | null;
};

/** A session whose tempo a video review can measure. */
export type ReviewedSession = LoggedSession & {
  avg_down_s: number | null;
  avg_up_s: number | null;
};

export type SessionsStatus<T> = {
  source: string | null;
  data: { generated_at: string; tracker_url: string | null; sessions: T[] } | null;
  error: string | null;
};

/** The sets of each day together, in the order they came. */
export function byDay<T extends LoggedSession>(sessions: T[]): T[][] {
  const days = new Map<string, T[]>();
  for (const s of sessions) days.set(sessionDay(s), [...(days.get(sessionDay(s)) ?? []), s]);
  return [...days.values()];
}

/** The highest value among a day's sets, so its lighter sets do not read as a step back. */
export function highest<T>(sets: T[], value: (set: T) => number | null): number | null {
  const values = sets.map(value).filter((v) => v !== null);
  return values.length ? Math.max(...values) : null;
}

/** Reps of a day's sets, naming what neighbours share only once: "225 lb × 7, 5, 5". */
export function formatSets<T extends LoggedSession>(sets: T[], wrap: (reps: string, set: T) => string): string {
  const runs: { set: T; reps: number[] }[] = [];
  for (const set of sets) {
    const last = runs[runs.length - 1];
    if (last && wrap("", last.set) === wrap("", set)) last.reps.push(set.reps);
    else runs.push({ set, reps: [set.reps] });
  }
  return runs.map((r) => wrap(r.reps.join(", "), r.set)).join(" · ");
}

/** One value when a day's sets agree, otherwise each set's in order. */
export function perSet<T>(sets: T[], text: (set: T) => string): string {
  const all = sets.map(text);
  return new Set(all).size === 1 ? all[0] : all.join(" · ");
}

/** A day's different notes, or null without any. */
export const joinNotes = (notes: (string | null)[]) => [...new Set(notes.filter(Boolean))].join(" · ") || null;

/** Running this close before a session may show in it. */
export const RUN_DAYS = 3;

const DAY = 24 * 3_600_000;

export const sessionDay = (session: LoggedSession) => session.recorded_at.slice(0, 10);

export const formatDegrees = (v: number | null) => (v === null ? "–" : `${v.toFixed(0)}°`);

/** Seconds down and up, one decimal each. */
export const formatTempo = (s: ReviewedSession) => [s.avg_down_s, s.avg_up_s].map((v) => (v === null ? "–" : v.toFixed(1))).join(" / ");

/** Meters run in the `days` before the session started, to see whether hard running shows in it. */
export function runMetersBefore(session: ReviewedSession, activities: Activity[], days: number): number {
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
