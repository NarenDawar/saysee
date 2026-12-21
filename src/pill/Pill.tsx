import { useEffect, useRef, useState } from "react";
import { copyText, dismissPill, getPillState, onPillLevel, onPillState } from "../shared/api";
import { CheckIcon, CloseIcon, InfoIcon } from "../shared/icons";
import type { PillState } from "../shared/types";

const BAR_FACTORS = [0.55, 0.8, 1, 0.8, 0.55];

const COPY_TITLES: Record<"focusMoved" | "elevated" | "failed", string> = {
  focusMoved: "You switched windows, so it wasn't typed",
  elevated: "That window is running as admin, so Saysee can't type into it",
  failed: "Saysee couldn't type into that window",
};

function barHeight(level: number, factor: number): number {
  const safeLevel = Number.isFinite(level) ? Math.max(0, level) : 0;
  const base = 4 + 16 * Math.min(1, safeLevel * 8);
  return Math.round(base * factor * 100) / 100;
}

function Bars({ level, thinking = false }: { level: number; thinking?: boolean }) {
  return (
    <span className="pill-bars" aria-hidden="true">
      {BAR_FACTORS.map((factor, index) => (
        <span
          key={index}
          className={thinking ? "pill-bar pill-bar--thinking" : "pill-bar"}
          style={thinking ? undefined : { height: `${barHeight(level, factor)}px` }}
        />
      ))}
    </span>
  );
}

export function Pill() {
  const [state, setState] = useState<PillState | null>(null);
  const [level, setLevel] = useState(0);
  const [copied, setCopied] = useState(false);
  const copyTimer = useRef<ReturnType<typeof setTimeout> | null>(null);

  useEffect(() => {
    let cancelled = false;
    let unlistenState: (() => void) | undefined;
    let unlistenLevel: (() => void) | undefined;

    const register = async () => {
      try {
        const initial = await getPillState();
        if (cancelled) return;
        setState(initial);
      } catch {
        if (cancelled) return;
      }
      if (cancelled) return;
      try {
        const unlisten = await onPillState((next) => {
          if (!cancelled) setState(next);
        });
        if (cancelled) {
          unlisten();
          return;
        }
        unlistenState = unlisten;
      } catch {
        if (cancelled) return;
      }
      if (cancelled) return;
      try {
        const unlisten = await onPillLevel((next) => {
          if (!cancelled) setLevel(next);
        });
        if (cancelled) {
          unlisten();
          return;
        }
        unlistenLevel = unlisten;
      } catch {
        // Ignore listener setup failures; the pill still renders its current state.
      }
    };

    void register();

    return () => {
      cancelled = true;
      unlistenState?.();
      unlistenLevel?.();
    };
  }, []);

  useEffect(() => {
    if (!state) return;
    let delay: number | null = null;
    if (state.kind === "done") delay = 900;
    else if (state.kind === "message") delay = 3000;
    else if (state.kind === "copy") delay = 12000;
    if (delay === null) return;
    const seq = state.seq;
    const timer = setTimeout(() => {
      void dismissPill(seq).catch(() => {});
    }, delay);
    return () => clearTimeout(timer);
  }, [state]);

  useEffect(() => {
    setCopied(false);
    if (copyTimer.current !== null) {
      clearTimeout(copyTimer.current);
      copyTimer.current = null;
    }
  }, [state]);

  useEffect(
    () => () => {
      if (copyTimer.current !== null) {
        clearTimeout(copyTimer.current);
        copyTimer.current = null;
      }
    },
    [],
  );

  if (!state || state.kind === "hidden") return null;

  const handleCopy = async () => {
    if (state.kind !== "copy") return;
    const { text, seq } = state;
    try {
      await copyText(text);
    } catch {
      return;
    }
    setCopied(true);
    if (copyTimer.current !== null) clearTimeout(copyTimer.current);
    copyTimer.current = setTimeout(() => {
      copyTimer.current = null;
      void dismissPill(seq).catch(() => {});
    }, 600);
  };

  const handleDismiss = () => {
    void dismissPill(state.seq).catch(() => {});
  };

  let content;
  if (state.kind === "listening") {
    content = (
      <>
        <Bars level={level} />
        <span>Listening</span>
      </>
    );
  } else if (state.kind === "thinking") {
    content = (
      <>
        <Bars level={level} thinking />
        <span>Thinking</span>
      </>
    );
  } else if (state.kind === "done") {
    content = (
      <>
        <span className="pill-icon pill-icon--ok">
          <CheckIcon />
        </span>
        <span>Typed</span>
      </>
    );
  } else if (state.kind === "message") {
    content = (
      <>
        <span className={state.tone === "error" ? "pill-icon pill-icon--error" : "pill-icon"}>
          <InfoIcon />
        </span>
        <span className="pill-message">{state.text}</span>
      </>
    );
  } else {
    content = (
      <>
        <div className="pill-copy-title">{COPY_TITLES[state.reason]}</div>
        <div className="pill-copy-text">{state.text}</div>
        <div className="pill-copy-actions">
          <button type="button" className="pill-copy-button" onClick={() => void handleCopy()}>
            {copied ? "Copied" : "Copy"}
          </button>
          <button
            type="button"
            className="pill-dismiss"
            aria-label="Dismiss"
            onClick={handleDismiss}
          >
            <CloseIcon />
          </button>
        </div>
      </>
    );
  }

  return (
    <div
      key={state.seq}
      className={`pill pill--${state.kind}`}
      role="status"
      aria-live="polite"
    >
      {content}
    </div>
  );
}
