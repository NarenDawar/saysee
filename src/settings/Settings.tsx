import { useEffect, useState } from "react";
import {
  cancelDownload,
  downloadModel,
  getSettings,
  listMicrophones,
  modelStatus,
  onModelProgress,
  saveSettings,
} from "../shared/api";
import { TrashIcon } from "../shared/icons";
import type { ModelProgress, ModelStatus, Settings as SettingsData, SpeechModel, Trigger } from "../shared/types";

const TRIGGERS: Trigger[] = ["rightCtrl", "rightAlt", "rightShift", "scrollLock"];

const TRIGGER_LABELS: Record<Trigger, string> = {
  rightCtrl: "Right Ctrl",
  rightAlt: "Right Alt",
  rightShift: "Right Shift",
  scrollLock: "Scroll Lock",
};

const MODELS: { model: SpeechModel; title: string; description: string }[] = [
  { model: "small", title: "Small", description: "More accurate · 190 MB" },
  { model: "base", title: "Base", description: "Faster on older PCs · 60 MB" },
];

function errorMessage(error: unknown): string {
  if (typeof error === "string") return error;
  if (error instanceof Error) return error.message;
  return String(error);
}

function withoutProgress(
  progress: Partial<Record<SpeechModel, ModelProgress>>,
  model: SpeechModel,
): Partial<Record<SpeechModel, ModelProgress>> {
  if (!(model in progress)) return progress;
  const next = { ...progress };
  delete next[model];
  return next;
}

export function Settings() {
  const [settings, setSettings] = useState<SettingsData | null>(null);
  const [microphones, setMicrophones] = useState<string[]>([]);
  const [statuses, setStatuses] = useState<ModelStatus[]>([]);
  const [progress, setProgress] = useState<Partial<Record<SpeechModel, ModelProgress>>>({});
  const [error, setError] = useState<string | null>(null);
  const [typeInput, setTypeInput] = useState("");

  useEffect(() => {
    let cancelled = false;
    let unlisten: (() => void) | undefined;

    const showError = (err: unknown) => {
      if (!cancelled) setError(errorMessage(err));
    };

    const load = async () => {
      try {
        const loaded = await getSettings();
        if (!cancelled) setSettings(loaded);
      } catch (err) {
        showError(err);
      }
      try {
        const devices = await listMicrophones();
        if (!cancelled) setMicrophones(devices);
      } catch (err) {
        showError(err);
      }
      try {
        const list = await modelStatus();
        if (!cancelled) setStatuses(list);
      } catch (err) {
        showError(err);
      }
    };

    const subscribe = async () => {
      try {
        const unsubscribe = await onModelProgress((event) => {
          if (cancelled) return;
          if (event.state === "running" || event.state === "failed") {
            setProgress((prev) => ({ ...prev, [event.model]: event }));
            return;
          }
          if (event.state === "cancelled") {
            setProgress((prev) => withoutProgress(prev, event.model));
            return;
          }
          setProgress((prev) => ({ ...prev, [event.model]: event }));
          void (async () => {
            try {
              const list = await modelStatus();
              if (!cancelled) setStatuses(list);
            } catch (err) {
              showError(err);
            } finally {
              if (!cancelled) setProgress((prev) => withoutProgress(prev, event.model));
            }
          })();
        });
        if (cancelled) unsubscribe();
        else unlisten = unsubscribe;
      } catch {
        // Ignore listener setup failures; settings still load and save.
      }
    };

    void load();
    void subscribe();

    return () => {
      cancelled = true;
      unlisten?.();
    };
  }, []);

  const showError = (err: unknown) => setError(errorMessage(err));

  const update = (patch: Partial<SettingsData>) => {
    if (!settings) return;
    const next = { ...settings, ...patch };
    void saveSettings(next)
      .then((saved) => setSettings(saved))
      .catch(showError);
  };

  const startDownload = (model: SpeechModel) => {
    setProgress((prev) => withoutProgress(prev, model));
    void downloadModel(model).catch(showError);
  };

  const selectModel = (model: SpeechModel) => {
    if (!settings) return;
    update({ speechModel: model });
    const status = statuses.find((entry) => entry.model === model);
    if (!status?.installed) startDownload(model);
  };

  const addTypeProcess = () => {
    if (!settings) return;
    const name = typeInput.trim();
    if (!name) return;
    if (settings.typeProcesses.some((entry) => entry.toLowerCase() === name.toLowerCase())) {
      setTypeInput("");
      return;
    }
    update({ typeProcesses: [...settings.typeProcesses, name] });
    setTypeInput("");
  };

  const removeTypeProcess = (name: string) => {
    if (!settings) return;
    update({ typeProcesses: settings.typeProcesses.filter((entry) => entry !== name) });
  };

  const keyLabel = settings ? TRIGGER_LABELS[settings.trigger] : "";
  const helpLine =
    settings?.mode === "toggle"
      ? `Press ${keyLabel} to start, press again to type.`
      : `Hold ${keyLabel} and speak. Let go to type.`;

  return (
    <main className="settings">
      <header className="settings-header">
        <h1>Saysee</h1>
        {settings && <p className="header-help">{helpLine}</p>}
        {error && (
          <p className="error" role="alert">
            {error}
          </p>
        )}
      </header>

      {settings && (
        <>
          <section className="section">
            <label className="section-title" htmlFor="trigger">
              Shortcut
            </label>
            <select
              id="trigger"
              className="control"
              value={settings.trigger}
              onChange={(event) => update({ trigger: event.target.value as Trigger })}
            >
              {TRIGGERS.map((trigger) => (
                <option key={trigger} value={trigger}>
                  {TRIGGER_LABELS[trigger]}
                </option>
              ))}
            </select>
            <div className="segmented" role="radiogroup" aria-label="Mode">
              <button
                type="button"
                role="radio"
                aria-checked={settings.mode === "hold"}
                className={settings.mode === "hold" ? "segment segment--selected" : "segment"}
                onClick={() => update({ mode: "hold" })}
              >
                Hold to talk
              </button>
              <button
                type="button"
                role="radio"
                aria-checked={settings.mode === "toggle"}
                className={settings.mode === "toggle" ? "segment segment--selected" : "segment"}
                onClick={() => update({ mode: "toggle" })}
              >
                Press to start and stop
              </button>
            </div>
          </section>

          <section className="section">
            <label className="section-title" htmlFor="microphone">
              Microphone
            </label>
            <select
              id="microphone"
              className="control"
              value={settings.microphone}
              onChange={(event) => update({ microphone: event.target.value })}
            >
              <option value="">System default</option>
              {microphones.map((microphone) => (
                <option key={microphone} value={microphone}>
                  {microphone}
                </option>
              ))}
            </select>
          </section>

          <section className="section">
            <h2 className="section-title">Speech model</h2>
            {MODELS.map(({ model, title, description }) => {
              const status = statuses.find((entry) => entry.model === model);
              const current = progress[model];
              const percent =
                current && current.total > 0
                  ? Math.floor((current.downloaded * 100) / current.total)
                  : 0;
              const running =
                current?.state === "running" ||
                current?.state === "done" ||
                (!current && status?.downloading === true);
              const installed = status?.installed ?? false;
              const failed = current?.state === "failed";

              return (
                <div className="model-item" key={model}>
                  <label className="model-row">
                    <input
                      type="radio"
                      name="speechModel"
                      value={model}
                      checked={settings.speechModel === model}
                      onChange={() => selectModel(model)}
                    />
                    <span className="model-copy">
                      <span className="model-title">{title}</span>
                      <span className="model-description">{description}</span>
                    </span>
                  </label>
                  <div className="model-side">
                    {running ? (
                      <div className="model-progress">
                        <div className="progress-track">
                          <div className="progress-fill" style={{ width: `${percent}%` }} />
                        </div>
                        <span className="progress-percent">{percent}%</span>
                        {current?.state !== "done" && (
                          <button
                            type="button"
                            className="text-button"
                            onClick={() => void cancelDownload().catch(showError)}
                          >
                            Cancel
                          </button>
                        )}
                      </div>
                    ) : installed ? (
                      <span className="model-installed">Installed</span>
                    ) : (
                      <button
                        type="button"
                        className="secondary-button"
                        onClick={() => startDownload(model)}
                      >
                        Download
                      </button>
                    )}
                  </div>
                  {failed && current?.message && (
                    <p className="model-error">{current.message}</p>
                  )}
                </div>
              );
            })}
          </section>

          <section className="section">
            <h2 className="section-title">Typing</h2>
            <label className="field-label" htmlFor="type-process">
              Apps that need typed text instead of paste
            </label>
            {settings.typeProcesses.length > 0 && (
              <ul className="type-list">
                {settings.typeProcesses.map((name) => (
                  <li key={name} className="type-row">
                    <span>{name}</span>
                    <button
                      type="button"
                      className="icon-button"
                      aria-label={`Remove ${name}`}
                      onClick={() => removeTypeProcess(name)}
                    >
                      <TrashIcon />
                    </button>
                  </li>
                ))}
              </ul>
            )}
            <div className="type-add">
              <input
                id="type-process"
                className="control"
                type="text"
                placeholder="WindowsTerminal.exe"
                value={typeInput}
                onChange={(event) => setTypeInput(event.target.value)}
                onKeyDown={(event) => {
                  if (event.key === "Enter") {
                    event.preventDefault();
                    addTypeProcess();
                  }
                }}
              />
              <button type="button" className="secondary-button" onClick={addTypeProcess}>
                Add
              </button>
            </div>
            <p className="help">Use the program's file name. Saysee types into these apps key by key.</p>
          </section>
        </>
      )}
    </main>
  );
}
