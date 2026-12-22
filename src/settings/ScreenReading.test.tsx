import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { ContextView, Settings as SettingsData } from "../shared/types";
import { ScreenReading } from "./ScreenReading";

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
  screenReading: true,
  blockedApps: [],
};

function okView(overrides: Partial<ContextView> = {}): ContextView {
  return {
    status: "ok",
    appKind: "code",
    processName: "Code.exe",
    terms: ["Alpha", "Beta", "Gamma"],
    promptTerms: 2,
    elapsedMs: 90,
    ...overrides,
  };
}

function mockBackend(view: ContextView | null | Promise<ContextView | null>) {
  invokeMock.mockImplementation(async (cmd: string) => {
    if (cmd === "get_last_context") return view;
    return undefined;
  });
}

function renderSection(overrides: {
  settings?: Partial<SettingsData>;
  view?: ContextView | null | Promise<ContextView | null>;
} = {}) {
  const settings = { ...baseSettings, ...overrides.settings };
  const update = vi.fn();
  mockBackend(overrides.view === undefined ? null : overrides.view);
  const result = render(<ScreenReading settings={settings} update={update} />);
  return { ...result, update, settings };
}

function fireContext(view: ContextView | null) {
  const handler = handlers["context://last"];
  if (!handler) throw new Error("no context listener");
  act(() => {
    handler({ payload: view });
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

describe("ScreenReading", () => {
  it("toggling the checkbox saves screenReading", async () => {
    const { update } = renderSection({ settings: { screenReading: true } });

    const toggle = screen.getByRole("checkbox", { name: "Read the window I'm typing in" });
    expect(toggle).toBeChecked();
    expect(toggle).toHaveAttribute("aria-describedby", "screen-reading-help");
    expect(
      screen.getByText("Names and code on screen get spelled right. Nothing is saved or sent anywhere."),
    ).toBeInTheDocument();

    fireEvent.click(toggle);
    expect(update).toHaveBeenCalledWith({ screenReading: false });
  });

  it("adding a blocked app saves it, trimmed", async () => {
    const { update } = renderSection({ settings: { blockedApps: ["1Password.exe"] } });

    const input = screen.getByPlaceholderText("KeePass.exe");
    fireEvent.change(input, { target: { value: " KeePass.exe " } });
    fireEvent.click(screen.getByRole("button", { name: "Add" }));

    expect(update).toHaveBeenCalledWith({
      blockedApps: ["1Password.exe", "KeePass.exe"],
    });
    expect(input).toHaveValue("");
  });

  it("removing a blocked app saves the remaining list", async () => {
    const { update } = renderSection({
      settings: { blockedApps: ["1Password.exe", "KeePass.exe"] },
    });

    fireEvent.click(screen.getByRole("button", { name: "Remove 1Password.exe" }));

    expect(update).toHaveBeenCalledWith({ blockedApps: ["KeePass.exe"] });
  });

  it("ignores case-insensitive duplicate blocked apps", async () => {
    const { update } = renderSection({ settings: { blockedApps: ["KeePass.exe"] } });

    const input = screen.getByPlaceholderText("KeePass.exe");
    fireEvent.change(input, { target: { value: "keepass.exe" } });
    fireEvent.click(screen.getByRole("button", { name: "Add" }));

    expect(update).not.toHaveBeenCalled();
    expect(input).toHaveValue("");
  });

  it("hides the blocked apps list while screen reading is off", () => {
    renderSection({ settings: { screenReading: false } });

    expect(screen.queryByText("Never read these apps")).not.toBeInTheDocument();
    expect(screen.queryByPlaceholderText("KeePass.exe")).not.toBeInTheDocument();
  });

  it("shows each status line", async () => {
    const cases: { view: ContextView; line: string }[] = [
      {
        view: okView({ processName: "Code.exe", appKind: "code", terms: Array(48).fill("Term"), elapsedMs: 90 }),
        line: "Code.exe · code · 48 terms in 90 ms",
      },
      {
        view: okView({ terms: ["Alpha"], promptTerms: 1, elapsedMs: 12 }),
        line: "Code.exe · code · 1 term in 12 ms",
      },
      {
        view: okView({ status: "password", terms: [], promptTerms: 0 }),
        line: "You were in a password field, so nothing was read.",
      },
      {
        view: okView({ status: "elevated", terms: [], promptTerms: 0 }),
        line: "That window runs as admin, so it can't be read.",
      },
      {
        view: okView({ status: "appBlocked", processName: "KeePass.exe", terms: [], promptTerms: 0 }),
        line: "KeePass.exe is on your never-read list.",
      },
      {
        view: okView({ status: "unreadable", processName: "KeePass.exe", terms: [], promptTerms: 0 }),
        line: "KeePass.exe didn't share its text.",
      },
      {
        view: okView({ status: "off", terms: [], promptTerms: 0 }),
        line: "Screen reading was off.",
      },
    ];

    for (const { view, line } of cases) {
      const { unmount } = renderSection({ view });
      expect(await screen.findByText(line)).toBeInTheDocument();
      unmount();
    }
  });

  it("shows the empty state when there is no last context", async () => {
    renderSection({ view: null });

    expect(
      await screen.findByText("Dictate something and the words Saysee picked up appear here."),
    ).toBeInTheDocument();
    expect(screen.getByRole("heading", { name: "What it saw last time" })).toBeInTheDocument();
  });

  it("shows no unusual words when ok has no terms", async () => {
    renderSection({ view: okView({ terms: [], promptTerms: 0 }) });

    expect(await screen.findByText("Code.exe · code · 0 terms in 90 ms")).toBeInTheDocument();
    expect(screen.getByText("No unusual words on screen.")).toBeInTheDocument();
  });

  it("splits terms at promptTerms", async () => {
    renderSection({ view: okView() });

    expect(await screen.findByText("Alpha, Beta")).toBeInTheDocument();
    expect(screen.getByText("Given to the speech model")).toBeInTheDocument();
    expect(screen.getByText("Also seen")).toBeInTheDocument();
    expect(screen.getByText("Gamma")).toBeInTheDocument();
  });

  it("uses This app when the process name is empty", async () => {
    renderSection({ view: okView({ processName: "", terms: ["Alpha"], promptTerms: 1 }) });

    expect(await screen.findByText("This app · code · 1 term in 90 ms")).toBeInTheDocument();
  });

  it("shows the first 60 also-seen terms and expands with Show all N", async () => {
    const alsoSeen = Array.from({ length: 65 }, (_, i) => `Word${String(i + 1).padStart(3, "0")}`);
    const view = okView({ terms: ["Prompt", ...alsoSeen], promptTerms: 1 });
    renderSection({ view });

    expect(await screen.findByText(/Word060/)).toBeInTheDocument();
    expect(screen.queryByText(/Word061/)).not.toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "Show all 65" }));
    expect(screen.getByText(/Word065/)).toBeInTheDocument();
  });

  it("a context://last event replaces the view", async () => {
    renderSection({ view: okView({ status: "off", terms: [], promptTerms: 0 }) });
    expect(await screen.findByText("Screen reading was off.")).toBeInTheDocument();

    fireContext(okView({ terms: ["Alpha"], promptTerms: 1 }));

    expect(await screen.findByText("Code.exe · code · 1 term in 90 ms")).toBeInTheDocument();
    expect(screen.queryByText("Screen reading was off.")).not.toBeInTheDocument();
  });

  it("an event that arrives before the fetch resolves wins over the fetched value", async () => {
    let resolveFetch: (value: ContextView | null) => void = () => {};
    const pending = new Promise<ContextView | null>((resolve) => {
      resolveFetch = resolve;
    });
    renderSection({ view: pending });
    await waitFor(() => expect(handlers["context://last"]).toBeDefined());

    fireContext(okView({ terms: ["EventTerm"], promptTerms: 1 }));

    await act(async () => {
      resolveFetch(okView({ status: "off", terms: [], promptTerms: 0 }));
      await Promise.resolve();
    });

    expect(screen.getByText("Code.exe · code · 1 term in 90 ms")).toBeInTheDocument();
    expect(screen.queryByText("Screen reading was off.")).not.toBeInTheDocument();
  });

  it("a new context collapses Show all", async () => {
    const alsoSeen = Array.from({ length: 65 }, (_, i) => `Word${String(i + 1).padStart(3, "0")}`);
    renderSection({ view: okView({ terms: alsoSeen, promptTerms: 0 }) });
    fireEvent.click(await screen.findByRole("button", { name: "Show all 65" }));
    expect(screen.getByText(/Word065/)).toBeInTheDocument();

    fireContext(okView({ terms: alsoSeen, promptTerms: 0 }));

    expect(screen.queryByText(/Word065/)).not.toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Show all 65" })).toBeInTheDocument();
  });
});
