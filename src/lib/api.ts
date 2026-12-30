import axios from "axios";
import { invoke, isTauri } from "@tauri-apps/api/core";
import type { Activity, OverviewStats, RecordPoint } from "../types";
import type { AiStatus, AskAnswer, ToolOutput, Turn } from "./ask";
import type { PersonalRecords, RankedEffort, RankingRow } from "./records";
import type { DateBounds } from "./recordRange";
import type { PullUpStatus } from "./pullUps";
import type { SquatStatus } from "./squats";
import type { StrengthStatus } from "./strength";
import type { WeightReading, WeightStatus } from "./weight";

type StorageInfo = {
  data_dir: string;
  db_path: string;
  fit_files_dir: string;
};

type SyncSummary = {
  scanned: number;
  imported: number;
  duplicates: number;
  blacklisted: number;
  skipped: number;
  failed: number;
};

type ClearBlacklistSummary = {
  removed: number;
};

type BlacklistCountSummary = {
  count: number;
};

export type GarminSyncProgress = {
  phase: "listing" | "downloading" | "finished";
  processed: number;
  total: number;
  downloaded: number;
  without_fit: number;
  rate_limited: boolean;
  errors: string[];
};

export type GarminStatus = {
  has_api_key: boolean;
  progress: GarminSyncProgress | null;
};

export function apiErrorMessage(error: unknown, fallback: string): string {
  if (axios.isAxiosError(error) && typeof error.response?.data?.error === "string") {
    return error.response.data.error;
  }
  if (error instanceof Error) return error.message;
  return typeof error === "string" ? error : fallback;
}

const configuredBase = (import.meta.env.VITE_API_BASE ?? "http://localhost:8080").replace(/\/$/, "");
const apiBase = configuredBase.endsWith("/api") ? configuredBase : `${configuredBase}/api`;

const SESSION_KEY = "sessionToken";
const SESSION_TS_KEY = "sessionTokenTs";
const SESSION_TTL_MS = 72 * 60 * 60 * 1000; // 72 hours

function isTauriRuntime(): boolean {
  return isTauri();
}

function getStoredSession(): string | null {
  const token = localStorage.getItem(SESSION_KEY);
  if (!token) return null;
  // Desktop (Tauri) tokens never expire — user logs out manually
  if (isTauriRuntime()) return token;
  const ts = localStorage.getItem(SESSION_TS_KEY);
  if (!ts) return null;
  if (Date.now() - Number(ts) > SESSION_TTL_MS) {
    localStorage.removeItem(SESSION_KEY);
    localStorage.removeItem(SESSION_TS_KEY);
    return null;
  }
  return token;
}

let sessionToken: string | null = getStoredSession();

const webClient = axios.create({
  baseURL: apiBase
});

webClient.interceptors.request.use((config) => {
  if (sessionToken) {
    config.headers["X-Session"] = sessionToken;
  }
  return config;
});

export const api = {
  setSession(token: string | null) {
    sessionToken = token;
    if (token) {
      localStorage.setItem(SESSION_KEY, token);
      if (!localStorage.getItem(SESSION_TS_KEY)) {
        localStorage.setItem(SESSION_TS_KEY, String(Date.now()));
      }
    } else {
      localStorage.removeItem(SESSION_KEY);
      localStorage.removeItem(SESSION_TS_KEY);
    }
  },

  getStoredSession,

  async status(): Promise<{ needs_onboarding: boolean }> {
    if (isTauriRuntime()) {
      return invoke("status");
    }
    const res = await webClient.get("/status");
    return res.data;
  },

  /** The desktop app needs no setup code: nobody else can reach it. */
  async onboard(username: string, password: string, setupCode: string) {
    if (isTauriRuntime()) {
      return invoke<{ token: string }>("onboard", { username, password });
    }
    const res = await webClient.post("/onboard", { username, password, setup_code: setupCode });
    return res.data;
  },

  async unlock(password: string) {
    if (isTauriRuntime()) {
      return invoke<{ token: string }>("unlock", { password });
    }
    const res = await webClient.post("/unlock", { password });
    return res.data;
  },

  async logout() {
    if (isTauriRuntime()) {
      await invoke("logout");
      return;
    }
    await webClient.post("/logout");
  },

  async importFit(file: File) {
    if (isTauriRuntime()) {
      const bytes = Array.from(new Uint8Array(await file.arrayBuffer()));
      return invoke("import_fit_bytes", { fileName: file.name, bytes });
    }

    const fd = new FormData();
    fd.append("file", file);
    try {
      const res = await webClient.post("/import-fit", fd);
      return res.data as { status: "ok" | "duplicate" | "skipped"; activity_id?: number };
    } catch (error) {
      if (axios.isAxiosError(error)) {
        if (!error.response) {
          throw new Error("network error: backend unreachable or upload rejected by size limit");
        }
        const details = (error.response?.data as { error?: string } | undefined)?.error;
        throw new Error(details ?? error.message);
      }
      throw error;
    }
  },

  async importActivityPath(path: string) {
    if (isTauriRuntime()) {
      return invoke("import_activity_path", { path });
    }
    throw new Error("path-based import is only supported in desktop mode");
  },

  async syncFitFiles(): Promise<SyncSummary> {
    if (isTauriRuntime()) {
      return invoke<SyncSummary>("sync_fit_files");
    }
    const res = await webClient.post("/sync-fit-files");
    return res.data;
  },

  async listSyncFiles(): Promise<string[]> {
    if (isTauriRuntime()) {
      return invoke<string[]>("list_sync_files");
    }
    const res = await webClient.get("/sync-fit-files/list");
    return res.data;
  },

  async processSyncFile(path: string): Promise<{ status: "imported" | "duplicate" | "blacklisted" | "skipped" | "ignored"; file: string }> {
    if (isTauriRuntime()) {
      return invoke("process_sync_file", { path });
    }
    const res = await webClient.post("/sync-fit-files/process", { path });
    return res.data;
  },

  async getStorageInfo(): Promise<StorageInfo> {
    if (isTauriRuntime()) {
      return invoke<StorageInfo>("get_storage_info");
    }
    const res = await webClient.get("/storage-info");
    return res.data;
  },

  async getGarminStatus(): Promise<GarminStatus> {
    if (isTauriRuntime()) {
      return invoke<GarminStatus>("garmin_status");
    }
    const res = await webClient.get<GarminStatus>("/garmin/status");
    return res.data;
  },

  async setGarminKey(apiKey: string | null): Promise<void> {
    if (isTauriRuntime()) {
      return invoke("set_garmin_key", { apiKey });
    }
    await webClient.put("/garmin/api-key", { api_key: apiKey });
  },

  async startGarminSync(): Promise<GarminSyncProgress> {
    if (isTauriRuntime()) {
      return invoke<GarminSyncProgress>("start_garmin_sync");
    }
    const res = await webClient.post<GarminSyncProgress>("/garmin/sync");
    return res.data;
  },

  async weightStatus(): Promise<WeightStatus> {
    if (isTauriRuntime()) {
      return invoke<WeightStatus>("weight_status");
    }
    const res = await webClient.get<WeightStatus>("/weight");
    return res.data;
  },

  async setWeightSource(source: string | null): Promise<void> {
    if (isTauriRuntime()) {
      return invoke("set_weight_source", { source });
    }
    await webClient.put("/weight/source", { source });
  },

  async startWeightSync(): Promise<void> {
    if (isTauriRuntime()) {
      return invoke("start_weight_sync");
    }
    await webClient.post("/weight/sync");
  },

  /** Saves checked values for a report on the review list; null skips the report for good. */
  async resolveWeightReview(key: string, reading: WeightReading | null): Promise<void> {
    if (isTauriRuntime()) {
      return invoke("resolve_weight_review", { key, reading });
    }
    await webClient.post("/weight/review", { key, reading });
  },

  async squatStatus(): Promise<SquatStatus> {
    if (isTauriRuntime()) {
      return invoke<SquatStatus>("squat_status");
    }
    const res = await webClient.get<SquatStatus>("/squats");
    return res.data;
  },

  async setSquatSource(source: string | null): Promise<void> {
    if (isTauriRuntime()) {
      return invoke("set_squat_source", { source });
    }
    await webClient.put("/squats/source", { source });
  },

  async pullUpStatus(): Promise<PullUpStatus> {
    if (isTauriRuntime()) {
      return invoke<PullUpStatus>("pull_up_status");
    }
    const res = await webClient.get<PullUpStatus>("/pull-ups");
    return res.data;
  },

  async setPullUpSource(source: string | null): Promise<void> {
    if (isTauriRuntime()) {
      return invoke("set_pull_up_source", { source });
    }
    await webClient.put("/pull-ups/source", { source });
  },

  async strengthStatus(): Promise<StrengthStatus> {
    if (isTauriRuntime()) {
      return invoke<StrengthStatus>("strength_status");
    }
    const res = await webClient.get<StrengthStatus>("/strength");
    return res.data;
  },

  async setStrengthSource(source: string | null): Promise<void> {
    if (isTauriRuntime()) {
      return invoke("set_strength_source", { source });
    }
    await webClient.put("/strength/source", { source });
  },

  async clearBlacklistedHashes(): Promise<ClearBlacklistSummary> {
    if (isTauriRuntime()) {
      const removed = await invoke<number>("clear_blacklisted_hashes");
      return { removed };
    }
    const res = await webClient.post("/blacklist/clear");
    return res.data;
  },

  async getBlacklistedHashCount(): Promise<BlacklistCountSummary> {
    if (isTauriRuntime()) {
      const count = await invoke<number>("get_blacklisted_hash_count");
      return { count };
    }
    const res = await webClient.get("/blacklist/count");
    return res.data;
  },

  async listActivities(): Promise<Activity[]> {
    if (isTauriRuntime()) {
      return invoke("list_activities");
    }
    const res = await webClient.get("/activities");
    return res.data;
  },

  async getOverview(): Promise<OverviewStats> {
    if (isTauriRuntime()) {
      return invoke("get_overview");
    }
    const res = await webClient.get("/overview");
    return res.data;
  },

  async getRecords(activityId: number, resolutionMs = 10000): Promise<RecordPoint[]> {
    if (isTauriRuntime()) {
      return invoke("get_records", { activityId, resolutionMs });
    }
    const res = await webClient.get(`/records/${activityId}`, {
      params: { resolution_ms: resolutionMs }
    });
    return res.data;
  },

  async renameActivity(activityId: number, name: string) {
    if (isTauriRuntime()) {
      return invoke("rename_activity", { activityId, name });
    }
    await webClient.patch(`/activities/${activityId}`, { name });
  },

  async deleteActivity(activityId: number) {
    if (isTauriRuntime()) {
      return invoke("delete_activity", { activityId });
    }
    await webClient.delete(`/activities/${activityId}`);
  },

  async verifySupporterCode(code: string): Promise<boolean> {
    if (isTauriRuntime()) {
      return invoke<boolean>("verify_supporter_code", { code });
    }
    const res = await webClient.post("/supporter/verify", { code });
    return res.data;
  },

  async getSupporterStatus(): Promise<boolean> {
    if (isTauriRuntime()) {
      return invoke<boolean>("get_supporter_status");
    }
    const res = await webClient.get("/supporter/status");
    return res.data;
  },

  async setSupporterStatus(active: boolean): Promise<boolean> {
    if (isTauriRuntime()) {
      return invoke<boolean>("set_supporter_status", { active });
    }
    const res = await webClient.post("/supporter/status", { active });
    return res.data;
  },

  // ── Ask panel (web build only for now) ──
  async ask(question: string, history: Turn[]): Promise<AskAnswer> {
    if (isTauriRuntime()) throw new Error(ASK_WEB_ONLY);
    const res = await webClient.post("/ask", { question, history }, { timeout: 25_000 });
    return res.data;
  },

  async askTool(name: string, input: Record<string, unknown>): Promise<ToolOutput> {
    if (isTauriRuntime()) throw new Error(ASK_WEB_ONLY);
    const res = await webClient.post("/ask/tool", { name, input });
    return res.data;
  },

  async aiStatus(): Promise<AiStatus> {
    if (isTauriRuntime()) return { key_source: "none", model: "" };
    const res = await webClient.get("/ai/status");
    return res.data;
  },

  async setAiKey(apiKey: string | null): Promise<void> {
    if (isTauriRuntime()) throw new Error(ASK_WEB_ONLY);
    await webClient.put("/ai/key", { api_key: apiKey });
  },

  async personalRecords(sport = "running", bounds: DateBounds = {}): Promise<PersonalRecords> {
    if (isTauriRuntime()) return { distances: [], excluded: [] };
    const res = await webClient.get("/personal-records", { params: { sport, ...bounds } });
    return res.data;
  },

  async distanceRanking(key: string, sport = "running", bounds: DateBounds = {}): Promise<RankingRow[]> {
    if (isTauriRuntime()) return [];
    const res = await webClient.get(`/personal-records/${encodeURIComponent(key)}`, { params: { sport, ...bounds } });
    return res.data;
  },

  async activityEfforts(activityId: number): Promise<RankedEffort[]> {
    if (isTauriRuntime()) return [];
    const res = await webClient.get(`/activities/${activityId}/efforts`);
    return res.data;
  },

  async recomputeStats(): Promise<{ processed: number; ms: number }> {
    if (isTauriRuntime()) throw new Error(ASK_WEB_ONLY);
    const res = await webClient.post("/stats/recompute", {}, { timeout: 300_000 });
    return res.data;
  }
};

const ASK_WEB_ONLY = "Ask is available in the web version for now.";
