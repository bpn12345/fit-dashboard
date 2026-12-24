import { describe, expect, it } from "vitest";
import { fromKg, isMorningReading, runTimes, toKg, weightTrend, type WeightReading } from "./weight";
import type { Activity } from "../types";

const run = (start: string, end: string) => ({ start: new Date(start).getTime(), end: new Date(end).getTime() });
const reading = (test_time: string, weight_kg: number, body_fat_pct: number | null = null): WeightReading =>
  ({ test_time, weight_kg, body_fat_pct, skeletal_muscle_kg: null });

describe("isMorningReading", () => {
  const runs = [run("2026-01-10T09:00:00", "2026-01-10T10:00:00")];

  it("counts readings before 11:00 on a day without a run", () => {
    expect(isMorningReading("2026-01-09T10:59:59", runs)).toBe(true);
    expect(isMorningReading("2026-01-09T11:00:00", runs)).toBe(false);
    expect(isMorningReading("2026-01-09T20:00:00", runs)).toBe(false);
  });

  it("leaves out readings up to 4 hours before a run, or after one that day", () => {
    expect(isMorningReading("2026-01-10T04:59:00", runs)).toBe(true);
    expect(isMorningReading("2026-01-10T05:00:00", runs)).toBe(false);
    expect(isMorningReading("2026-01-10T09:30:00", runs)).toBe(false);
    expect(isMorningReading("2026-01-10T10:30:00", runs)).toBe(false);
    expect(isMorningReading("2026-01-11T07:00:00", runs)).toBe(true);
  });

  it("leaves out a reading within 6 hours of a run that ended after midnight", () => {
    const late = [run("2026-01-10T23:30:00", "2026-01-11T00:30:00")];
    expect(isMorningReading("2026-01-11T06:00:00", late)).toBe(false);
    expect(isMorningReading("2026-01-11T07:00:00", late)).toBe(true);
  });
});

it("takes only runs from the activity list, reading their times as UTC", () => {
  const activity = (sport: string) => ({ sport, start_ts_utc: "2026-01-10 09:00:00", end_ts_utc: "2026-01-10T10:00:00Z" }) as Activity;
  expect(runTimes([activity("running"), activity("breathwork")])).toEqual([
    { start: Date.UTC(2026, 0, 10, 9), end: Date.UTC(2026, 0, 10, 10) },
  ]);
});

describe("weightTrend", () => {
  it("averages the 7 days ending on each reading", () => {
    const trend = weightTrend([
      reading("2026-01-01T07:00:00", 80), reading("2026-01-07T09:00:00", 82), reading("2026-01-08T06:00:00", 84),
    ], "weight_kg", "km");
    expect(trend.map((p) => p.average)).toEqual([80, 81, 83]);
  });

  it("skips readings without the value and never converts a percentage", () => {
    const trend = weightTrend([reading("2026-01-01T07:00:00", 80), reading("2026-01-02T07:00:00", 80, 20)], "body_fat_pct", "mi");
    expect(trend).toEqual([{ time: "2026-01-02T07:00:00", value: 20, average: 20 }]);
  });
});

it("shows pounds with miles and converts back without drift", () => {
  expect(fromKg(100, "mi")).toBeCloseTo(220.46, 2);
  expect(fromKg(100, "km")).toBe(100);
  expect(toKg(fromKg(72.5, "mi"), "mi")).toBeCloseTo(72.5, 10);
});
