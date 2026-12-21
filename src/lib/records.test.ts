import { describe, expect, it } from "vitest";
import { effortLabel, nextSort, progressionPoints, rankBadge, sortRanking, zoomForRunEffort } from "./records";

describe("records helpers", () => {
  it("labels distances in plain words", () => {
    expect(effortLabel("400m")).toBe("400 m");
    expect(effortLabel("1mi")).toBe("1 mile");
    expect(effortLabel("10mi")).toBe("10 miles");
    expect(effortLabel("half")).toBe("Half marathon");
    expect(effortLabel("15k")).toBe("15 km");
    expect(effortLabel("unknown")).toBe("unknown");
  });

  it("badges only the top three", () => {
    expect(rankBadge(1)).toBe("PR");
    expect(rankBadge(2)).toBe("2nd");
    expect(rankBadge(3)).toBe("3rd");
    expect(rankBadge(4)).toBeNull();
    // First within a limited time range is not necessarily a personal record.
    expect(rankBadge(1, true)).toBe("Best");
    expect(rankBadge(2, true)).toBe("2nd");
  });

  it("plots record progression with time left to right and faster higher", () => {
    const pts = progressionPoints(
      [{ date: "2026-01-01", duration_s: 1500 }, { date: "2026-01-11", duration_s: 1400 }, { date: "2026-01-21", duration_s: 1300 }],
      100, 40,
    );
    expect(pts).toEqual([[0, 40], [50, 20], [100, 0]]);
  });

  it("handles a single record point", () => {
    expect(progressionPoints([{ date: "2026-01-01", duration_s: 1300 }], 100, 40)).toEqual([[50, 20]]);
    expect(progressionPoints([], 100, 40)).toEqual([]);
  });

  it("zooms a run's chart to one of its own efforts", () => {
    expect(zoomForRunEffort({ start_offset_s: 600, end_offset_s: 1850 }, [{ timestamp_ms: 0 }, { timestamp_ms: 2_500_000 }]))
      .toEqual({ start: 24, end: 74 });
    expect(zoomForRunEffort({ start_offset_s: 0, end_offset_s: 10 }, [])).toBeNull();
  });
});

describe("ranking sort", () => {
  const rows = [
    { rank: 1, activity_id: 7, date: "2026-02-14", duration_s: 1250, pace_s_per_km: 250, start_offset_s: 0, end_offset_s: 1250, activity_distance_m: 12000 },
    { rank: 2, activity_id: 3, date: "2025-12-20", duration_s: 1428, pace_s_per_km: 285.6, start_offset_s: 0, end_offset_s: 1428, activity_distance_m: 14000 },
    { rank: 3, activity_id: 1, date: "2026-01-10", duration_s: 1666, pace_s_per_km: 333.2, start_offset_s: 0, end_offset_s: 1666, activity_distance_m: 6000 },
  ];
  const ids = (r: typeof rows) => r.map((x) => x.activity_id);

  it("sorts by time, date or run length in either direction", () => {
    expect(ids(sortRanking(rows, "time", "asc"))).toEqual([7, 3, 1]);
    expect(ids(sortRanking(rows, "time", "desc"))).toEqual([1, 3, 7]);
    expect(ids(sortRanking(rows, "date", "desc"))).toEqual([7, 1, 3]);
    expect(ids(sortRanking(rows, "date", "asc"))).toEqual([3, 1, 7]);
    expect(ids(sortRanking(rows, "length", "desc"))).toEqual([3, 7, 1]);
  });

  it("does not change the input order", () => {
    sortRanking(rows, "date", "asc");
    expect(ids(rows)).toEqual([7, 3, 1]);
  });

  it("flips direction when the same column is chosen again", () => {
    expect(nextSort({ key: "time", dir: "asc" }, "time")).toEqual({ key: "time", dir: "desc" });
    expect(nextSort({ key: "time", dir: "desc" }, "date")).toEqual({ key: "date", dir: "desc" });
    expect(nextSort({ key: "date", dir: "desc" }, "time")).toEqual({ key: "time", dir: "asc" });
  });
});
