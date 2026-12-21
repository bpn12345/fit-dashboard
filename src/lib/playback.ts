// Route replay speeds and keyboard shortcuts for the activity map. Pure, so they can be tested.

export type PlaybackOption = 1 | 2 | 4 | 8 | 16 | 32 | 64 | 128 | 256 | "fit30";

export const PLAYBACK_OPTIONS: readonly PlaybackOption[] = [1, 2, 4, 8, 16, 32, 64, 128, 256, "fit30"];

const FIT_SECONDS = 30;

/** Real-time multiplier for an option. "fit30" replays the whole activity in 30 seconds. */
export function playbackSpeed(option: PlaybackOption, totalElapsedSeconds: number): number {
  if (option === "fit30") return Math.max(1, totalElapsedSeconds / FIT_SECONDS);
  return option;
}

export function playbackLabel(option: PlaybackOption): string {
  return option === "fit30" ? `${FIT_SECONDS} s` : `${option}x`;
}

export type ShortcutAction = "toggle" | "forward" | "back" | "faster" | "slower";

const FORM_TAGS = new Set(["INPUT", "TEXTAREA", "SELECT", "BUTTON"]);

/** Action for a key press, or null when the key is not a shortcut or the user is typing. */
export function shortcutAction(key: string, targetTag: string): ShortcutAction | null {
  if (FORM_TAGS.has(targetTag.toUpperCase())) return null;
  switch (key) {
    case " ": return "toggle";
    case "ArrowRight": return "forward";
    case "ArrowLeft": return "back";
    case "]": return "faster";
    case "[": return "slower";
    default: return null;
  }
}

/** Moves the playhead by about 1% of the route (at least one point), within the route. */
export function stepIndex(index: number, direction: 1 | -1, pointCount: number): number {
  const step = Math.max(1, Math.round(pointCount / 100));
  return Math.min(Math.max(0, pointCount - 1), Math.max(0, index + direction * step));
}
