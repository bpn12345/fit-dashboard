import type { LoggedSession, SessionsStatus } from "./sessions";

export type StrengthSession = LoggedSession & {
  exercise: string;
  /** 0 is bodyweight. */
  weight_lb: number;
};

export type StrengthStatus = SessionsStatus<StrengthSession>;
