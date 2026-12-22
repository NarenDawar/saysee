export type Trigger = "rightCtrl" | "rightAlt" | "rightShift" | "scrollLock";
export type Mode = "hold" | "toggle";
export type SpeechModel = "small" | "base";

export interface Settings {
  trigger: Trigger;
  mode: Mode;
  microphone: string;
  speechModel: SpeechModel;
  typeProcesses: string[];
  screenReading: boolean;
  blockedApps: string[];
}

export type ContextStatus = "ok" | "off" | "appBlocked" | "password" | "elevated" | "unreadable";
export type AppKind = "code" | "chat" | "email" | "prose";

export interface ContextView {
  status: ContextStatus;
  appKind: AppKind;
  processName: string;
  terms: string[];
  promptTerms: number;
  elapsedMs: number;
}

export interface ModelStatus {
  model: SpeechModel;
  label: string;
  sizeBytes: number;
  installed: boolean;
  downloading: boolean;
}

export interface ModelProgress {
  model: SpeechModel;
  downloaded: number;
  total: number;
  state: "running" | "done" | "failed" | "cancelled";
  message: string | null;
}

export type PillState =
  | { kind: "hidden"; seq: number }
  | { kind: "listening"; seq: number }
  | { kind: "thinking"; seq: number }
  | { kind: "done"; seq: number }
  | { kind: "message"; seq: number; text: string; tone: "info" | "error" }
  | { kind: "copy"; seq: number; text: string; reason: "focusMoved" | "elevated" | "failed" };
