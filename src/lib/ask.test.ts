import { describe, expect, it } from "vitest";
import {
  activityIds,
  chipSentence,
  chips,
  formatDistance,
  formatDuration,
  formatPace,
  listFilters,
  localDate,
  pushTurn,
  zoomForEffort,
  type AskRow,
} from "./ask";

const row = (id: number, date: string, sport = "running"): AskRow => ({
  activity_id: id,
  date,
  sport,
  distance_km: 5,
  duration_s: 1500,
  avg_pace_s_per_km: 300,
  avg_heart_rate: null,
  elevation_gain_m: null,
});

describe("formatting", () => {
  it("formats durations as m:ss under an hour and h:mm:ss above", () => {
    expect(formatDuration(1250)).toBe("20:50");
    expect(formatDuration(59.6)).toBe("1:00");
    expect(formatDuration(3725)).toBe("1:02:05");
  });

  it("formats pace per km or per mile", () => {
    expect(formatPace(250, "km")).toBe("4:10 /km");
    expect(formatPace(250, "mi")).toBe("6:42 /mi");
  });

  it("formats distance in the chosen unit", () => {
    expect(formatDistance(9.3, "km")).toBe("9.3 km");
    expect(formatDistance(16.09, "mi")).toBe("10.0 mi");
  });
});

describe("chips", () => {
  it("builds tool calls with local calendar dates", () => {
    const today = new Date(2026, 11, 13); // 13 Dec 2026, local time
    const byId = Object.fromEntries(chips(today).map((c) => [c.id, c]));
    expect(Object.keys(byId)).toEqual(["fastest5k", "fastest10k", "longestRun", "topLongestThisYear", "kmPerMonthThisYear", "runsThisMonth"]);
    expect(byId.fastest5k).toMatchObject({ tool: "best_effort", input: { distance: "5k", sport: "running" } });
    expect(byId.topLongestThisYear.input).toMatchObject({ metric: "distance", order: "desc", date_from: "2026-01-01", limit: 5 });
    expect(byId.kmPerMonthThisYear.input).toMatchObject({ metric: "distance", period: "month", date_from: "2026-01-01" });
    expect(byId.runsThisMonth.input).toMatchObject({ date_from: "2026-12-01", date_to: "2026-12-13" });
  });

  it("uses local dates, not UTC", () => {
    expect(localDate(new Date(2026, 0, 1, 0, 30))).toBe("2026-01-01");
  });
});

describe("results to existing flows", () => {
  it("lists unique activity ids in result order", () => {
    expect(activityIds({ kind: "efforts", rows: [row(3, "2026-01-01"), row(1, "2026-02-01"), row(3, "2026-01-01")], total_matches: 3 })).toEqual([3, 1]);
    expect(activityIds({ kind: "totals", rows: [{ period: "2026-01", value: 10, unit: "km", activities: 2 }], total_matches: 2 })).toEqual([]);
  });

  it("turns result rows into sidebar filters covering their dates", () => {
    const f = listFilters({ kind: "activities", rows: [row(1, "2026-03-05"), row(2, "2025-11-20")], total_matches: 2 });
    expect(f.sport).toBe("running");
    expect(localDate(f.dateFrom!)).toBe("2025-11-20");
    expect(localDate(f.dateTo!)).toBe("2026-03-05");
  });

  it("leaves the sport filter open when results mix sports", () => {
    const f = listFilters({ kind: "activities", rows: [row(1, "2026-03-05"), row(2, "2026-03-06", "walking")], total_matches: 2 });
    expect(f.sport).toBeUndefined();
  });

  it("zooms the chart to the best-effort stretch as percentages", () => {
    expect(zoomForEffort(600, 1850, 2500)).toEqual({ start: 24, end: 74 });
    expect(zoomForEffort(-5, 3000, 2500)).toEqual({ start: 0, end: 100 });
    expect(zoomForEffort(10, 20, 0)).toBeNull();
  });

  it("keeps only the last three turns for follow-ups", () => {
    let h = pushTurn([], { question: "q1", answer: "a1" });
    for (let i = 2; i <= 5; i++) h = pushTurn(h, { question: `q${i}`, answer: `a${i}` });
    expect(h.map((t) => t.question)).toEqual(["q3", "q4", "q5"]);
  });
});

describe("chip answers without AI", () => {
  it("words each kind of result", () => {
    const effort = { ...row(2, "2026-02-14"), effort: "5k", effort_duration_s: 1250, effort_pace_s_per_km: 250 };
    expect(chipSentence({ kind: "efforts", rows: [effort], total_matches: 4 }, "km"))
      .toBe("Fastest 5k: 20:50 (4:10 /km) on 14 Feb 2026, out of 4 activities.");
    expect(chipSentence({ kind: "activities", rows: [{ ...row(3, "2025-12-20"), distance_km: 14 }], total_matches: 4 }, "km"))
      .toBe("Top result: 14.0 km on 20 Dec 2025, out of 4 matching activities.");
    expect(chipSentence({ kind: "totals", rows: [
      { period: "2026-01", value: 6, unit: "km", activities: 1 },
      { period: "2026-02", value: 12, unit: "km", activities: 1 },
    ], total_matches: 2 }, "km")).toBe("18.0 km in total across 2 periods (2 activities).");
    expect(chipSentence({ kind: "activities", rows: [], total_matches: 0 }, "km")).toBe("No matching activities.");
  });

  it("converts totals to miles", () => {
    expect(chipSentence({ kind: "totals", rows: [{ period: "2026", value: 16.09, unit: "km", activities: 3 }], total_matches: 3 }, "mi"))
      .toBe("10.0 mi in total across 1 period (3 activities).");
  });
});
