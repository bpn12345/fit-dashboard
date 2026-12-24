import { expect, it } from "vitest";
import { PULL_UP_METRICS, type PullUpSession } from "./pullUps";
import { formatDegrees, formatTempo } from "./sessions";

const session = (over: Partial<PullUpSession>) => ({ reps: 7, avg_down_s: null, avg_up_s: null, avg_elbow_bottom_deg: null, ...over }) as PullUpSession;

it("charts a measured value and leaves a missing one out", () => {
  const values = (s: PullUpSession) => PULL_UP_METRICS.map(({ key }) => s[key]);
  expect(values(session({ avg_down_s: 1.25 }))).toEqual([7, 1.25, null]);
});

it("shows down before up, and a dash for what was not measured", () => {
  expect(formatTempo(session({ avg_down_s: 2, avg_up_s: 0.84 }))).toBe("2.0 / 0.8");
  expect(formatTempo(session({ avg_down_s: 2 }))).toBe("2.0 / –");
  expect(formatDegrees(170.5)).toBe("171°");
  expect(formatDegrees(null)).toBe("–");
});
