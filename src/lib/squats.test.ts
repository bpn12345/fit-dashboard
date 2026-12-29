import { describe, expect, it } from "vitest";
import type { Activity } from "../types";
import { bestPerDay } from "./sessions";
import { metricValue, runMetersBefore, trackerLink, type SquatSession } from "./squats";

const session = (recorded_at: string, over: Partial<SquatSession> = {}) =>
  ({ id: "a", recorded_at, weight_lb: 100, avg_extra_lean_deg: null, ...over }) as SquatSession;
const activity = (sport: string, start_ts_utc: string, distance_m: number) => ({ sport, start_ts_utc, distance_m }) as Activity;

describe("runMetersBefore", () => {
  it("adds up runs in the days before the session, reading its offset", () => {
    // 03:00 UTC on the 10th.
    const squat = session("2026-01-09T21:00:00-06:00");
    const activities = [
      activity("running", "2026-01-10 02:00:00", 1000), // an hour before
      activity("trail_running", "2026-01-07 03:00:00", 2000), // exactly 3 days before
      activity("running", "2026-01-07 02:59:00", 4000), // just too early
      activity("running", "2026-01-10 04:00:00", 8000), // after the session
      activity("cycling", "2026-01-09 12:00:00", 16000),
    ];
    expect(runMetersBefore(squat, activities, 3)).toBe(3000);
  });
});

it("converts weight but not angles, and keeps missing values missing", () => {
  const squat = session("2026-01-09T21:00:00-06:00", { avg_lean_bottom_deg: 30 });
  expect(metricValue(squat, "weight_lb", "mi")).toBeCloseTo(100);
  expect(metricValue(squat, "weight_lb", "km")).toBeCloseTo(45.36, 2);
  expect(metricValue(squat, "avg_lean_bottom_deg", "km")).toBe(30);
  expect(metricValue(squat, "avg_extra_lean_deg", "mi")).toBeNull();
});

it("links only to a claude.ai page", () => {
  expect(trackerLink("https://claude.ai/artifact/abc")).toBe("https://claude.ai/artifact/abc");
  for (const bad of ["javascript:alert(1)", "https://claude.ai.evil.example/a", "http://claude.ai/a", null]) expect(trackerLink(bad)).toBeNull();
});

it("charts the best set of each day, in order", () => {
  const sets = [["05", 200], ["05", 225], ["05", 185], ["07", 230]].map(([d, weight_lb]) => session(`2026-01-${d}T18:00:00-06:00`, { weight_lb: Number(weight_lb) }));
  expect(bestPerDay(sets, (s) => s.weight_lb)).toEqual([{ day: "2026-01-05", value: 225 }, { day: "2026-01-07", value: 230 }]);
  expect(bestPerDay(sets.slice(0, 1), () => null)).toEqual([{ day: "2026-01-05", value: null }]);
});
