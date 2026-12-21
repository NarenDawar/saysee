import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { PillState } from "../shared/types";
import { Pill } from "./Pill";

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

function fire(event: string, payload: unknown) {
  const handler = handlers[event];
  if (!handler) throw new Error(`no listener for ${event}`);
  act(() => {
    handler({ payload });
  });
}

async function flush() {
  await act(async () => {
    await Promise.resolve();
    await Promise.resolve();
  });
}

function mockInitial(state: PillState) {
  invokeMock.mockImplementation(async (cmd: string) => {
    if (cmd === "get_pill_state") return state;
    return undefined;
  });
}

function renderPill(state: PillState) {
  mockInitial(state);
  return render(<Pill />);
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
  vi.useRealTimers();
});

describe("Pill", () => {
  it("renders nothing when hidden", async () => {
    const { container } = renderPill({ kind: "hidden", seq: 1 });
    await flush();
    expect(container).toBeEmptyDOMElement();
  });

  it("renders Listening and drives bar heights from the level", async () => {
    const { container } = renderPill({ kind: "listening", seq: 1 });
    await flush();
    expect(screen.getByText("Listening")).toBeInTheDocument();
    expect(screen.getByRole("status")).toHaveAttribute("aria-live", "polite");

    fire("pill://level", { level: 0.125 });

    const bars = container.querySelectorAll<HTMLElement>(".pill-bar");
    expect(bars).toHaveLength(5);
    expect(bars[2].style.height).toBe("20px");
    expect(bars[0].style.height).toBe("11px");
  });

  it("renders Thinking", async () => {
    renderPill({ kind: "thinking", seq: 1 });
    await flush();
    expect(screen.getByText("Thinking")).toBeInTheDocument();
  });

  it("renders Typed", async () => {
    renderPill({ kind: "done", seq: 1 });
    await flush();
    expect(screen.getByText("Typed")).toBeInTheDocument();
  });

  it("renders message text", async () => {
    renderPill({ kind: "message", seq: 1, text: "Saysee needs a model", tone: "info" });
    await flush();
    expect(screen.getByText("Saysee needs a model")).toBeInTheDocument();
  });

  it.each([
    ["focusMoved", "You switched windows, so it wasn't typed"],
    ["elevated", "That window is running as admin, so Saysee can't type into it"],
    ["failed", "Saysee couldn't type into that window"],
  ] as const)("shows the copy title and text for %s", async (reason, title) => {
    renderPill({ kind: "copy", seq: 3, text: "hello world", reason });
    await flush();
    expect(screen.getByText(title)).toBeInTheDocument();
    expect(screen.getByText("hello world")).toBeInTheDocument();
  });

  it("copy calls copy_text then dismiss_pill after 600 ms", async () => {
    vi.useFakeTimers();
    renderPill({ kind: "copy", seq: 4, text: "some text", reason: "failed" });
    await flush();

    const copyButton = screen.getByRole("button", { name: "Copy" });
    await act(async () => {
      fireEvent.click(copyButton);
      await Promise.resolve();
    });

    expect(invokeMock).toHaveBeenCalledWith("copy_text", { text: "some text" });
    expect(screen.getByRole("button", { name: "Copied" })).toBeInTheDocument();

    await act(async () => {
      vi.advanceTimersByTime(599);
      await Promise.resolve();
    });
    expect(invokeMock).not.toHaveBeenCalledWith("dismiss_pill", { seq: 4 });

    await act(async () => {
      vi.advanceTimersByTime(1);
      await Promise.resolve();
    });
    expect(invokeMock).toHaveBeenCalledWith("dismiss_pill", { seq: 4 });
  });

  it("done auto-dismisses after 900 ms with the right seq", async () => {
    vi.useFakeTimers();
    renderPill({ kind: "done", seq: 7 });
    await flush();

    await act(async () => {
      vi.advanceTimersByTime(899);
      await Promise.resolve();
    });
    expect(invokeMock).not.toHaveBeenCalledWith("dismiss_pill", { seq: 7 });

    await act(async () => {
      vi.advanceTimersByTime(1);
      await Promise.resolve();
    });
    expect(invokeMock).toHaveBeenCalledWith("dismiss_pill", { seq: 7 });
  });

  it("a newer state cancels the older timer", async () => {
    vi.useFakeTimers();
    renderPill({ kind: "done", seq: 1 });
    await flush();

    await act(async () => {
      vi.advanceTimersByTime(500);
      await Promise.resolve();
    });

    fire("pill://state", { kind: "message", seq: 2, text: "later", tone: "info" });

    await act(async () => {
      vi.advanceTimersByTime(1000);
      await Promise.resolve();
    });
    expect(invokeMock).not.toHaveBeenCalledWith("dismiss_pill", { seq: 1 });
    expect(invokeMock).not.toHaveBeenCalledWith("dismiss_pill", { seq: 2 });

    await act(async () => {
      vi.advanceTimersByTime(2000);
      await Promise.resolve();
    });
    expect(invokeMock).toHaveBeenCalledWith("dismiss_pill", { seq: 2 });
    expect(invokeMock).not.toHaveBeenCalledWith("dismiss_pill", { seq: 1 });
  });

  it("dismiss button dismisses immediately", async () => {
    renderPill({ kind: "copy", seq: 9, text: "abc", reason: "focusMoved" });
    await flush();
    await act(async () => {
      fireEvent.click(screen.getByRole("button", { name: "Dismiss" }));
      await Promise.resolve();
    });
    expect(invokeMock).toHaveBeenCalledWith("dismiss_pill", { seq: 9 });
  });
});
