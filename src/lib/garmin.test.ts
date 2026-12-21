import { describe, expect, it } from "vitest";
import { garminResult } from "./garmin";

describe("garminResult", () => {
  it("reports new downloads that were imported", () => {
    expect(garminResult(2, { imported: 2 })).toEqual({ key: "garmin.downloadedAndImported", params: { downloaded: 2, imported: 2 } });
  });

  it("says when files downloaded earlier were imported now", () => {
    expect(garminResult(0, { imported: 3 })).toEqual({ key: "garmin.importedEarlier", params: { count: 3 } });
  });

  it("says up to date when nothing was downloaded or imported", () => {
    expect(garminResult(0, { imported: 0 })).toEqual({ key: "garmin.upToDate", params: {} });
  });

  it("points to the sidebar when the import failed", () => {
    expect(garminResult(1, null)).toEqual({ key: "garmin.downloadedImportFailed", params: { count: 1 } });
    expect(garminResult(0, null)).toEqual({ key: "garmin.importFailed", params: {} });
  });
});
