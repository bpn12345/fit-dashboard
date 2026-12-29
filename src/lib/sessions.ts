import type { Activity } from "../types";
import { parseUtcDate } from "./time";

/** What every reviewed training session has, whatever the exercise. */
export type ReviewedSession = {
  id: string;
  /** Local time with its offset. */
  recorded_at: string;
  /** Empty when a squat session was logged without a video. */
  clip: string;
  reps: number;
  verdict: string | null;
  fix: string | null;
  avg_down_s: number | null;
  avg_up_s: number | null;
};

export type SessionsStatus<T> = {
  source: string | null;
  data: { generated_at: string; tracker_url: string | null; sessions: T[] } | null;
  error: string | null;
};

/** Running this close before a session may show in it. */
export const RUN_DAYS = 3;

const DAY = 24 * 3_600_000;

export const sessionDay = (session: ReviewedSession) => session.recorded_at.slice(0, 10);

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
