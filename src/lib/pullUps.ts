import type { ReviewedSession, SessionsStatus } from "./sessions";

export type PullUpSession = ReviewedSession & {
  /** Seconds from the first pull to the end of the last rep. */
  set_s: number | null;
  /** 180 is a straight arm. */
  avg_elbow_bottom_deg: number | null;
};

export type PullUpStatus = SessionsStatus<PullUpSession>;

export const PULL_UP_METRICS = [
  { key: "reps", unit: "" },
  { key: "avg_down_s", unit: " s" },
  { key: "avg_elbow_bottom_deg", unit: "°" },
] as const;
