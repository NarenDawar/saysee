import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type {
  ContextView,
  ModelProgress,
  ModelStatus,
  PillState,
  Settings,
  SpeechModel,
} from "./types";

export function getSettings(): Promise<Settings> {
  return invoke<Settings>("get_settings");
}

export function saveSettings(settings: Settings): Promise<Settings> {
  return invoke<Settings>("save_settings", { settings });
}

export function listMicrophones(): Promise<string[]> {
  return invoke<string[]>("list_microphones");
}

export function modelStatus(): Promise<ModelStatus[]> {
  return invoke<ModelStatus[]>("model_status");
}

export function downloadModel(model: SpeechModel): Promise<void> {
  return invoke<void>("download_model", { model });
}

export function cancelDownload(): Promise<void> {
  return invoke<void>("cancel_download");
}

export function copyText(text: string): Promise<void> {
  return invoke<void>("copy_text", { text });
}

export function dismissPill(seq: number): Promise<void> {
  return invoke<void>("dismiss_pill", { seq });
}

export function getPillState(): Promise<PillState> {
  return invoke<PillState>("get_pill_state");
}

export function onPillState(handler: (state: PillState) => void): Promise<UnlistenFn> {
  return listen<PillState>("pill://state", (event) => handler(event.payload));
}

export function onPillLevel(handler: (level: number) => void): Promise<UnlistenFn> {
  return listen<{ level: number }>("pill://level", (event) => handler(event.payload.level));
}

export function onModelProgress(handler: (progress: ModelProgress) => void): Promise<UnlistenFn> {
  return listen<ModelProgress>("model://progress", (event) => handler(event.payload));
}

export function getLastContext(): Promise<ContextView | null> {
  return invoke<ContextView | null>("get_last_context");
}

export function onContext(handler: (view: ContextView | null) => void): Promise<UnlistenFn> {
  return listen<ContextView | null>("context://last", (event) => handler(event.payload));
}
