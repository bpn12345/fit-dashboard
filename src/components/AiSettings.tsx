import { useEffect, useState } from "react";
import { api, apiErrorMessage } from "../lib/api";
import type { AiStatus } from "../lib/ask";
import { useTranslation } from "../lib/i18n";
import { openExternalLink } from "../lib/links";

/** Settings → AI assistant: the Anthropic API key and a manual records recompute. */
export function AiSettings({ visible }: { visible: boolean }) {
  const { t } = useTranslation();
  const [status, setStatus] = useState<AiStatus | null>(null);
  const [key, setKey] = useState("");
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState<string | null>(null);

  useEffect(() => {
    if (visible) api.aiStatus().then(setStatus).catch(() => setStatus(null));
  }, [visible]);

  async function saveKey(value: string | null) {
    setBusy(true); setMessage(null);
    try {
      await api.setAiKey(value);
      setKey("");
      setStatus(await api.aiStatus());
    } catch (e) {
      setMessage(apiErrorMessage(e, t("ask.error")));
    } finally {
      setBusy(false);
    }
  }

  async function recompute() {
    setBusy(true); setMessage(null);
    try {
      const r = await api.recomputeStats();
      setMessage(t("ai.recomputed", { count: r.processed, seconds: (r.ms / 1000).toFixed(1) }));
    } catch (e) {
      setMessage(apiErrorMessage(e, t("ask.error")));
    } finally {
      setBusy(false);
    }
  }

  const fromEnv = status?.key_source === "environment";
  return (
    <section className="storage-box" aria-labelledby="ai-settings-title">
      <strong id="ai-settings-title">{t("ai.title")}</strong>
      {!fromEnv && (
        <form className="garmin-key-form" onSubmit={(e) => { e.preventDefault(); if (key.trim()) void saveKey(key.trim()); }}>
          <label className="small" htmlFor="ai-api-key">{t("ai.apiKey")}</label>
          <div className="garmin-key-row">
            <input id="ai-api-key" type="password" value={key} onChange={(e) => setKey(e.target.value)}
              autoComplete="off" spellCheck={false} disabled={busy} />
            <button className="btn-primary" type="submit" disabled={busy || !key.trim()}>{t("sidebar.save")}</button>
          </div>
        </form>
      )}
      {fromEnv ? <p className="small" role="status">{t("ai.keyFromEnv")}</p>
        : status?.key_source === "settings" ? <p className="small" role="status">{t("ai.keySaved")}</p>
        : <a className="small" href="https://console.anthropic.com/settings/keys" target="_blank" rel="noopener noreferrer" onClick={openExternalLink}>{t("ai.getKey")}</a>}
      <p className="small">{t("ai.privacy")}</p>
      <div className="garmin-actions">
        <button className="btn-secondary" type="button" disabled={busy} onClick={() => void recompute()}>{t("ai.recompute")}</button>
        {status?.key_source === "settings" && (
          <button className="btn-secondary" type="button" disabled={busy} onClick={() => void saveKey(null)}>{t("ai.removeKey")}</button>
        )}
      </div>
      {message && <p className="small" role="status">{message}</p>}
    </section>
  );
}
