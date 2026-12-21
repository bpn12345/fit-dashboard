import { beforeEach, describe, expect, it, vi } from "vitest";

const saved = new Map<string, string>();
vi.stubGlobal("localStorage", {
  getItem: (k: string) => saved.get(k) ?? null,
  setItem: (k: string, v: string) => void saved.set(k, v),
  removeItem: (k: string) => void saved.delete(k),
});

const KEY = "fitDashboard.settings";

async function freshStore() {
  vi.resetModules();
  const { useSettingsStore } = await import("./settingsStore");
  useSettingsStore.getState().hydrate();
  return useSettingsStore.getState();
}

describe("distance unit setting", () => {
  beforeEach(() => saved.clear());

  it("defaults to miles when nothing is saved", async () => {
    expect((await freshStore()).distanceUnit).toBe("mi");
  });

  it("defaults to miles when saved settings have no unit", async () => {
    saved.set(KEY, JSON.stringify({ theme: "dark" }));
    expect((await freshStore()).distanceUnit).toBe("mi");
  });

  it("keeps kilometres when that was chosen", async () => {
    saved.set(KEY, JSON.stringify({ distanceUnit: "km" }));
    expect((await freshStore()).distanceUnit).toBe("km");
  });
});
