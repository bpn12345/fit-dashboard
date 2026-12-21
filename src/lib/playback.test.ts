import { describe, expect, it } from "vitest";
import { PLAYBACK_OPTIONS, playbackLabel, playbackSpeed, shortcutAction, stepIndex } from "./playback";

describe("playback speeds", () => {
  it("offers 1x up to 256x and a fit-to-30-seconds mode", () => {
    expect(PLAYBACK_OPTIONS).toEqual([1, 2, 4, 8, 16, 32, 64, 128, 256, "fit30"]);
  });

  it("fit-to-30-seconds replays any length in 30 s", () => {
    expect(playbackSpeed("fit30", 6000)).toBe(200); // 1 h 40 min run
    expect(playbackSpeed("fit30", 1500)).toBe(50);
    expect(playbackSpeed("fit30", 10)).toBe(1); // never slower than real time
    expect(playbackSpeed(64, 6000)).toBe(64);
  });

  it("labels each option", () => {
    expect(playbackLabel(128)).toBe("128x");
    expect(playbackLabel("fit30")).toBe("30 s");
  });
});

describe("keyboard shortcuts", () => {
  it("maps keys to actions and ignores typing in form fields", () => {
    expect(shortcutAction(" ", "DIV")).toBe("toggle");
    expect(shortcutAction("ArrowRight", "BODY")).toBe("forward");
    expect(shortcutAction("ArrowLeft", "BODY")).toBe("back");
    expect(shortcutAction("]", "BODY")).toBe("faster");
    expect(shortcutAction("[", "BODY")).toBe("slower");
    expect(shortcutAction(" ", "INPUT")).toBeNull();
    expect(shortcutAction("ArrowRight", "SELECT")).toBeNull();
    expect(shortcutAction("x", "BODY")).toBeNull();
  });

  it("steps by about 1% of the route, clamped to the ends", () => {
    expect(stepIndex(500, 1, 6000)).toBe(560);
    expect(stepIndex(10, -1, 6000)).toBe(0);
    expect(stepIndex(5990, 1, 6000)).toBe(5999);
    expect(stepIndex(3, 1, 50)).toBe(4);
  });
});
