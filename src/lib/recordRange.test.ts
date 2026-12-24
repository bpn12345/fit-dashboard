import { describe, expect, it } from "vitest";
import { deltaToPr, parseStoredRange, rangeFor, yearsWithRuns } from "./recordRange";

const day = (s: string) => {
  const [y, m, d] = s.split("-").map(Number);
  return new Date(y, m - 1, d, 15, 30);
};

describe("rangeFor", () => {
  it("leaves all time open", () => {
    expect(rangeFor({ preset: "all" }, day("2026-12-21"))).toEqual({});
  });

  it("starts this year on 1 January, even on 1 January", () => {
    expect(rangeFor({ preset: "ytd" }, day("2026-12-21"))).toEqual({ from: "2026-01-01", to: "2026-12-21" });
    expect(rangeFor({ preset: "ytd" }, day("2026-01-01"))).toEqual({ from: "2026-01-01", to: "2026-01-01" });
  });

  it("counts the last N days including today", () => {
    expect(rangeFor({ preset: "30d" }, day("2026-03-01"))).toEqual({ from: "2026-01-31", to: "2026-03-01" });
    expect(rangeFor({ preset: "90d" }, day("2026-12-21"))).toEqual({ from: "2026-09-23", to: "2026-12-21" });
  });

  it("counts whole months back and clamps month ends", () => {
    expect(rangeFor({ preset: "6m" }, day("2026-03-31"))).toEqual({ from: "2025-10-01", to: "2026-03-31" });
    expect(rangeFor({ preset: "12m" }, day("2026-12-21"))).toEqual({ from: "2025-12-22", to: "2026-12-21" });
    expect(rangeFor({ preset: "12m" }, day("2024-02-29"))).toEqual({ from: "2023-03-01", to: "2024-02-29" });
  });

  it("covers a whole calendar year", () => {
    expect(rangeFor({ preset: "year", year: 2024 }, day("2026-12-21"))).toEqual({ from: "2024-01-01", to: "2024-12-31" });
  });

  it("passes custom dates through and leaves blank ends open", () => {
    expect(rangeFor({ preset: "custom", from: "2025-05-01", to: "2025-06-30" }, day("2026-12-21"))).toEqual({ from: "2025-05-01", to: "2025-06-30" });
    expect(rangeFor({ preset: "custom", from: "2025-05-01", to: "" }, day("2026-12-21"))).toEqual({ from: "2025-05-01" });
  });
});

describe("yearsWithRuns", () => {
  it("lists distinct years of running activities, newest first", () => {
    const acts = [
      { sport: "running", start_ts_utc: "2024-05-01 10:00:00" },
      { sport: "Running", start_ts_utc: "2026-01-02T08:00:00Z" },
      { sport: "cycling", start_ts_utc: "2022-03-01 10:00:00" },
      { sport: "running", start_ts_utc: "2024-12-31 10:00:00" },
    ];
    expect(yearsWithRuns(acts)).toEqual([2026, 2024]);
  });
});

describe("deltaToPr", () => {
  const e = (activity_id: number, duration_s: number) => ({ activity_id, duration_s });
  it("is zero when the range best is the PR", () => {
    expect(deltaToPr(e(7, 1309), e(7, 1309))).toBe(0);
  });
  it("is how much slower the range best is", () => {
    expect(deltaToPr(e(8, 1351), e(7, 1309))).toBe(42);
  });
  it("matches the two times as shown, to the second", () => {
    expect(deltaToPr(e(8, 1449.4), e(7, 1361.6))).toBe(87); // 24:09 and 22:42
  });
  it("is null without a run in the range", () => {
    expect(deltaToPr(null, e(7, 1309))).toBeNull();
    expect(deltaToPr(e(7, 1309), null)).toBeNull();
  });
});

describe("parseStoredRange", () => {
  it("restores a saved range and falls back to all time on junk", () => {
    expect(parseStoredRange('{"preset":"90d"}')).toEqual({ preset: "90d" });
    expect(parseStoredRange('{"preset":"year","year":2025}')).toEqual({ preset: "year", year: 2025 });
    expect(parseStoredRange('{"preset":"custom","from":"2025-01-01","to":"2025-02-01"}')).toEqual({ preset: "custom", from: "2025-01-01", to: "2025-02-01" });
    expect(parseStoredRange(null)).toEqual({ preset: "all" });
    expect(parseStoredRange("not json")).toEqual({ preset: "all" });
    expect(parseStoredRange('{"preset":"forever"}')).toEqual({ preset: "all" });
    expect(parseStoredRange('{"preset":"year","year":"x"}')).toEqual({ preset: "all" });
  });
});
