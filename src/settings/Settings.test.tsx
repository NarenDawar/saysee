import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { ModelProgress, ModelStatus, Settings as SettingsData } from "../shared/types";
import { Settings } from "./Settings";

const invokeMock = vi.fn();
const listenMock = vi.fn();

vi.mock("@tauri-apps/api/core", () => ({
  invoke: (...args: unknown[]) => invokeMock(...args),
}));

vi.mock("@tauri-apps/api/event", () => ({
  listen: (...args: unknown[]) => listenMock(...args),
}));

type Handler = (event: { payload: unknown }) => void;

let handlers: Record<string, Handler> = {};

const baseSettings: SettingsData = {
  trigger: "rightCtrl",
  mode: "hold",
  microphone: "",
  speechModel: "small",
  typeProcesses: [],
  screenReading: false,
  blockedApps: [],
};

const statuses: ModelStatus[] = [
  { model: "small", label: "Small", sizeBytes: 190098681, installed: true, downloading: false },
  { model: "base", label: "Base", sizeBytes: 59721011, installed: false, downloading: false },
];

function mockBackend(overrides: { settings?: Partial<SettingsData> } = {}) {
  const settings = { ...baseSettings, ...overrides.settings };
  invokeMock.mockImplementation(async (cmd: string, args?: Record<string, unknown>) => {
    switch (cmd) {
      case "get_settings":
        return settings;
      case "save_settings":
        return args?.settings;
      case "list_microphones":
        return ["Microphone One"];
      case "model_status":
        return statuses;
      case "download_model":
      case "cancel_download":
        return undefined;
      case "get_last_context":
        return null;
      default:
        return undefined;
    }
  });
}

async function renderSettings(overrides: { settings?: Partial<SettingsData> } = {}) {
  mockBackend(overrides);
  const result = render(<Settings />);
  await screen.findByRole("heading", { name: "Saysee" });
  await waitFor(() => expect(invokeMock).toHaveBeenCalledWith("get_settings"));
  return result;
}

function fireProgress(payload: ModelProgress) {
  const handler = handlers["model://progress"];
  if (!handler) throw new Error("no progress listener");
  act(() => {
    handler({ payload });
  });
}

beforeEach(() => {
  handlers = {};
  invokeMock.mockReset();
  listenMock.mockReset();
  listenMock.mockImplementation(async (event: string, handler: Handler) => {
    handlers[event] = handler;
    return () => {
      delete handlers[event];
    };
  });
});

afterEach(() => {
  cleanup();
});

describe("Settings", () => {
  it("loads and shows the settings", async () => {
    await renderSettings({
      settings: { microphone: "", speechModel: "small", mode: "hold", trigger: "rightCtrl" },
    });

    expect(screen.getByRole("heading", { name: "Saysee" })).toBeInTheDocument();
    expect(screen.getByText("Hold Right Ctrl and speak. Let go to type.")).toBeInTheDocument();
    await waitFor(() => expect(screen.getByLabelText("Shortcut")).toHaveValue("rightCtrl"));
    expect(screen.getByRole("radio", { name: /Small/ })).toBeChecked();
    expect(screen.getByRole("radio", { name: "Hold to talk" })).toHaveAttribute(
      "aria-checked",
      "true",
    );
    expect(screen.getByText("Installed")).toBeInTheDocument();
  });

  it("changing mode calls save_settings with mode toggle", async () => {
    await renderSettings();
    await waitFor(() => expect(screen.getByLabelText("Shortcut")).toHaveValue("rightCtrl"));

    await act(async () => {
      fireEvent.click(screen.getByRole("radio", { name: "Press to start and stop" }));
      await Promise.resolve();
    });

    expect(invokeMock).toHaveBeenCalledWith("save_settings", {
      settings: { ...baseSettings, mode: "toggle" },
    });
    await waitFor(() =>
      expect(screen.getByRole("radio", { name: "Press to start and stop" })).toHaveAttribute(
        "aria-checked",
        "true",
      ),
    );
    expect(screen.getByText("Press Right Ctrl to start, press again to type.")).toBeInTheDocument();
  });

  it("Download click calls download_model with base", async () => {
    await renderSettings();
    await waitFor(() => expect(screen.getByText("Installed")).toBeInTheDocument());

    await act(async () => {
      fireEvent.click(screen.getByRole("button", { name: "Download" }));
      await Promise.resolve();
    });

    expect(invokeMock).toHaveBeenCalledWith("download_model", { model: "base" });
  });

  it("a running progress event with downloaded 50 / total 200 shows 25%", async () => {
    await renderSettings();
    await waitFor(() => expect(screen.getByText("Installed")).toBeInTheDocument());
    await waitFor(() => expect(handlers["model://progress"]).toBeDefined());

    fireProgress({
      model: "base",
      downloaded: 50,
      total: 200,
      state: "running",
      message: null,
    });

    expect(await screen.findByText("25%")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Cancel" })).toBeInTheDocument();
  });

  it("adding Foo.exe saves typeProcesses and ignores case-insensitive duplicates", async () => {
    await renderSettings();
    await waitFor(() => expect(screen.getByLabelText("Shortcut")).toHaveValue("rightCtrl"));

    const input = screen.getByPlaceholderText("WindowsTerminal.exe");
    fireEvent.change(input, { target: { value: " Foo.exe " } });
    await act(async () => {
      fireEvent.click(screen.getByRole("button", { name: "Add" }));
      await Promise.resolve();
    });

    expect(invokeMock).toHaveBeenCalledWith("save_settings", {
      settings: { ...baseSettings, typeProcesses: ["Foo.exe"] },
    });
    await waitFor(() => expect(screen.getByText("Foo.exe")).toBeInTheDocument());
    expect(input).toHaveValue("");

    const saveCallsBefore = invokeMock.mock.calls.filter(([cmd]) => cmd === "save_settings").length;
    fireEvent.change(input, { target: { value: "foo.exe" } });
    await act(async () => {
      fireEvent.click(screen.getByRole("button", { name: "Add" }));
      await Promise.resolve();
    });

    const saveCallsAfter = invokeMock.mock.calls.filter(([cmd]) => cmd === "save_settings").length;
    expect(saveCallsAfter).toBe(saveCallsBefore);
    expect(screen.getAllByText("Foo.exe")).toHaveLength(1);
  });

  it("an invoke rejection shows the error", async () => {
    await renderSettings();
    await waitFor(() => expect(screen.getByLabelText("Shortcut")).toHaveValue("rightCtrl"));

    invokeMock.mockRejectedValueOnce("Saysee couldn't save your settings.");
    await act(async () => {
      fireEvent.click(screen.getByRole("radio", { name: "Press to start and stop" }));
      await Promise.resolve();
    });

    expect(await screen.findByRole("alert")).toHaveTextContent(
      "Saysee couldn't save your settings.",
    );
  });
});
