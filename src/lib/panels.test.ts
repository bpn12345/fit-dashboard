import { describe, expect, it } from "vitest";
import { neighborPanel, panelKeyAction, type PanelKey } from "./panels";

const key = (k: string, extra: Partial<PanelKey> = {}): PanelKey => ({
  key: k, shiftKey: false, metaKey: false, ctrlKey: false, altKey: false, targetTag: "DIV", ...extra,
});

describe("neighborPanel", () => {
  const ids = ["hr", "map", "speed"];

  it("moves forward and back in page order", () => {
    expect(neighborPanel(ids, "hr", 1)).toBe("map");
    expect(neighborPanel(ids, "speed", -1)).toBe("map");
  });

  it("wraps around at both ends", () => {
    expect(neighborPanel(ids, "speed", 1)).toBe("hr");
    expect(neighborPanel(ids, "hr", -1)).toBe("speed");
  });

  it("stays put when the panel is alone or no longer on the page", () => {
    expect(neighborPanel(["hr"], "hr", 1)).toBe("hr");
    expect(neighborPanel(ids, "power", 1)).toBe("power");
  });
});

describe("panelKeyAction", () => {
  it("expands the panel under the pointer with F", () => {
    expect(panelKeyAction(key("f"), null, "map")).toEqual({ type: "expand", id: "map" });
    expect(panelKeyAction(key("F", { shiftKey: true }), null, "map")).toEqual({ type: "expand", id: "map" });
  });

  it("does nothing with F when the pointer is not over a panel", () => {
    expect(panelKeyAction(key("f"), null, null)).toBeNull();
  });

  it("closes with F or Escape", () => {
    expect(panelKeyAction(key("f"), "map", "hr")).toEqual({ type: "close" });
    expect(panelKeyAction(key("Escape"), "map", null)).toEqual({ type: "close" });
  });

  it("moves with Shift and the arrow keys only while a panel is expanded", () => {
    expect(panelKeyAction(key("ArrowRight", { shiftKey: true }), "map", null)).toEqual({ type: "move", step: 1 });
    expect(panelKeyAction(key("ArrowLeft", { shiftKey: true }), "map", null)).toEqual({ type: "move", step: -1 });
    expect(panelKeyAction(key("ArrowRight", { shiftKey: true }), null, "map")).toBeNull();
  });

  it("leaves plain arrows and space to the map playback", () => {
    for (const k of ["ArrowRight", "ArrowLeft", " "]) expect(panelKeyAction(key(k), "map", "map")).toBeNull();
  });

  it("leaves browser shortcuts such as Cmd+F alone", () => {
    expect(panelKeyAction(key("f", { metaKey: true }), null, "map")).toBeNull();
    expect(panelKeyAction(key("f", { ctrlKey: true }), "map", "map")).toBeNull();
    expect(panelKeyAction(key("f", { altKey: true }), null, "map")).toBeNull();
  });

  it("does not take keys typed into a form field, except Escape", () => {
    for (const targetTag of ["INPUT", "SELECT", "TEXTAREA"]) {
      expect(panelKeyAction(key("f", { targetTag }), "map", "map")).toBeNull();
      expect(panelKeyAction(key("ArrowRight", { targetTag, shiftKey: true }), "map", null)).toBeNull();
      expect(panelKeyAction(key("Escape", { targetTag }), "map", null)).toEqual({ type: "close" });
    }
  });

  it("still works after using a checkbox or the playback slider", () => {
    for (const targetType of ["checkbox", "range"]) {
      expect(panelKeyAction(key("f", { targetTag: "INPUT", targetType }), "map", null)).toEqual({ type: "close" });
    }
  });
});
