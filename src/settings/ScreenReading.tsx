import { useEffect, useState } from "react";
import { getLastContext, onContext } from "../shared/api";
import type { ContextView, Settings } from "../shared/types";
import { AppList } from "./AppList";

interface ScreenReadingProps {
  settings: Settings;
  update: (patch: Partial<Settings>) => void;
}

const ALSO_SEEN_LIMIT = 60;

function processLabel(processName: string): string {
  return processName || "This app";
}

function statusLine(view: ContextView): string {
  switch (view.status) {
    case "ok": {
      const count = view.terms.length;
      return `${processLabel(view.processName)} · ${view.appKind} · ${count} ${
        count === 1 ? "term" : "terms"
      } in ${view.elapsedMs} ms`;
    }
    case "password":
      return "You were in a password field, so nothing was read.";
    case "elevated":
      return "That window runs as admin, so it can't be read.";
    case "appBlocked":
      return `${processLabel(view.processName)} is on your never-read list.`;
    case "unreadable":
      return `${processLabel(view.processName)} didn't share its text.`;
    case "off":
      return "Screen reading was off.";
  }
}

export function ScreenReading({ settings, update }: ScreenReadingProps) {
  const [view, setView] = useState<ContextView | null>(null);
  const [showAll, setShowAll] = useState(false);

  useEffect(() => {
    let cancelled = false;
    let unlisten: (() => void) | undefined;
    let eventSeen = false;

    const load = async () => {
      try {
        const last = await getLastContext();
        if (!cancelled && !eventSeen) {
          setView(last);
          setShowAll(false);
        }
      } catch {
        // Ignore read failures; the section still works without a last view.
      }
    };

    const subscribe = async () => {
      try {
        const unsubscribe = await onContext((next) => {
          if (cancelled) return;
          eventSeen = true;
          setView(next);
          setShowAll(false);
        });
        if (cancelled) unsubscribe();
        else unlisten = unsubscribe;
      } catch {
        // Ignore listener setup failures; the last view still loads.
      }
    };

    void load();
    void subscribe();

    return () => {
      cancelled = true;
      unlisten?.();
    };
  }, []);

  const promptTerms = view ? view.terms.slice(0, view.promptTerms) : [];
  const alsoSeen = view ? view.terms.slice(view.promptTerms) : [];
  const visibleAlsoSeen = showAll ? alsoSeen : alsoSeen.slice(0, ALSO_SEEN_LIMIT);

  return (
    <section className="section">
      <h2 className="section-title">Screen reading</h2>
      <div className="checkbox-row">
        <input
          id="screen-reading"
          type="checkbox"
          checked={settings.screenReading}
          aria-describedby="screen-reading-help"
          onChange={(event) => update({ screenReading: event.target.checked })}
        />
        <label htmlFor="screen-reading">Read the window I'm typing in</label>
      </div>
      <p id="screen-reading-help" className="help">
        Names and code on screen get spelled right. Nothing is saved or sent anywhere.
      </p>
      {settings.screenReading && (
        <div className="blocked-apps">
          <AppList
            id="blocked-app"
            label="Never read these apps"
            placeholder="KeePass.exe"
            names={settings.blockedApps}
            onChange={(blockedApps) => update({ blockedApps })}
          />
        </div>
      )}

      <h3 className="saw-title">What it saw last time</h3>
      {view ? (
        <>
          <p className="saw-line">{statusLine(view)}</p>
          {view.status === "ok" && view.terms.length === 0 && (
            <p className="saw-line">No unusual words on screen.</p>
          )}
          {promptTerms.length > 0 && (
            <div className="term-group">
              <p className="term-label">Given to the speech model</p>
              <p className="term-text">{promptTerms.join(", ")}</p>
            </div>
          )}
          {alsoSeen.length > 0 && (
            <div className="term-group">
              <p className="term-label term-label--muted">Also seen</p>
              <p className="term-text term-text--muted">{visibleAlsoSeen.join(", ")}</p>
              {!showAll && alsoSeen.length > ALSO_SEEN_LIMIT && (
                <button type="button" className="text-button" onClick={() => setShowAll(true)}>
                  Show all {alsoSeen.length}
                </button>
              )}
            </div>
          )}
        </>
      ) : (
        <p className="saw-line">Dictate something and the words Saysee picked up appear here.</p>
      )}
    </section>
  );
}
