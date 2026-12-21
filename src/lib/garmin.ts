/** What one Garmin sync did: files downloaded, then how many the follow-up import added (null = it failed). */
export function garminResult(downloaded: number, importResult: { imported: number } | null): {
  key: string;
  params: Record<string, number>;
} {
  if (importResult === null) {
    return downloaded > 0
      ? { key: "garmin.downloadedImportFailed", params: { count: downloaded } }
      : { key: "garmin.importFailed", params: {} };
  }
  const { imported } = importResult;
  if (downloaded > 0) return { key: "garmin.downloadedAndImported", params: { downloaded, imported } };
  if (imported > 0) return { key: "garmin.importedEarlier", params: { count: imported } };
  return { key: "garmin.upToDate", params: {} };
}
