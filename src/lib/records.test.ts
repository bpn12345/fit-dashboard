import { describe, expect, it } from "vitest";
import { effortLabel, progressionPoints, rankBadge, zoomForRunEffort } from "./records";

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
