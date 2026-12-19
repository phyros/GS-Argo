import { useEffect, useState, type FormEvent } from "react";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import { disable as disableAutostart, enable as enableAutostart } from "@tauri-apps/plugin-autostart";
import { isTauri, updateSettings } from "../lib/tauri";
import type { Update } from "../lib/updater";
import type { AppSettings, ConflictPolicy, LocalDeviceInfo } from "../types/argo";

interface SettingsViewProps {
  settings: AppSettings | null;
  localInfo: LocalDeviceInfo | null;
  appVersion: string;
  availableUpdate: Update | null;
  checkingUpdate: boolean;
  installingUpdate: boolean;
  updateProgress: number | null;
  updateStatusText: string | null;
  onCheckUpdates: () => void;
  onInstallUpdate: () => void;
  onSaved: (updated: AppSettings) => void;
  onNotify: (kind: "success" | "error" | "info", message: string) => void;
}

export function SettingsView({
  settings,
  localInfo,
  appVersion,
  availableUpdate,
  checkingUpdate,
  installingUpdate,
  updateProgress,
  updateStatusText,
  onCheckUpdates,
  onInstallUpdate,
  onSaved,
  onNotify,
}: SettingsViewProps) {
  const [form, setForm] = useState<AppSettings | null>(settings);
  const [saving, setSaving] = useState(false);

  useEffect(() => {
    setForm(settings);
  }, [settings]);

  if (!form) return null;

  const pickDownloadDir = async () => {
    const dir = await openDialog({ directory: true, multiple: false });
    if (typeof dir === "string") {
      setForm({ ...form, defaultDownloadDir: dir });
    }
  };

  const handleSubmit = async (e: FormEvent) => {
    e.preventDefault();
    setSaving(true);
    try {
      const saved = await updateSettings(form);
      if (isTauri()) {
        try {
          if (saved.launchAtLogin) {
            await enableAutostart();
          } else {
            await disableAutostart();
          }
        } catch {
          // Autostart registration may be unavailable in unpackaged dev builds
        }
      }
      onSaved(saved);
      onNotify("success", "Settings saved.");
    } catch (err) {
      onNotify("error", `Failed to save settings: ${String(err)}`);
    } finally {
      setSaving(false);
    }
  };

  return (
    <form
      onSubmit={handleSubmit}
      className="rounded-2xl border p-5 space-y-5 max-w-2xl"
      style={{
        backgroundColor: "var(--bg-surface)",
        borderColor: "var(--border-subtle)",
      }}
    >
      <div className="space-y-1.5">
        <label htmlFor="device-name" className="block text-sm font-medium">
          Device Name
        </label>
        <input
          id="device-name"
          type="text"
          required
          value={form.deviceName}
          onChange={(e) => setForm({ ...form, deviceName: e.target.value })}
          className="w-full px-3 py-2 rounded-lg border text-sm"
          style={{
            backgroundColor: "var(--bg-canvas)",
            borderColor: "var(--border-subtle)",
          }}
        />
      </div>

      <div className="space-y-1.5">
        <label htmlFor="download-dir" className="block text-sm font-medium">
          Default Download Folder
        </label>
        <div className="flex gap-2">
          <input
            id="download-dir"
            type="text"
            required
            value={form.defaultDownloadDir}
            onChange={(e) => setForm({ ...form, defaultDownloadDir: e.target.value })}
            className="flex-1 px-3 py-2 rounded-lg border text-sm"
            style={{
              backgroundColor: "var(--bg-canvas)",
              borderColor: "var(--border-subtle)",
            }}
          />
          <button
            type="button"
            onClick={pickDownloadDir}
            className="px-3 py-2 rounded-lg border text-sm font-medium hover:bg-black/5 dark:hover:bg-white/5 cursor-pointer"
            style={{ borderColor: "var(--border-subtle)" }}
          >
            Browse
          </button>
        </div>
      </div>

      <div className="grid grid-cols-1 sm:grid-cols-2 gap-4">
        <div className="space-y-1.5">
          <label htmlFor="conflict-policy" className="block text-sm font-medium">
            Default File Conflict Policy
          </label>
          <select
            id="conflict-policy"
            value={form.defaultConflictPolicy}
            onChange={(e) =>
              setForm({
                ...form,
                defaultConflictPolicy: e.target.value as ConflictPolicy,
              })
            }
            className="w-full px-3 py-2 rounded-lg border text-sm"
            style={{
              backgroundColor: "var(--bg-canvas)",
              borderColor: "var(--border-subtle)",
            }}
          >
            <option value="auto_rename">Auto-rename (file (1).ext)</option>
            <option value="overwrite">Overwrite existing</option>
            <option value="skip">Skip existing</option>
          </select>
        </div>

        <div className="space-y-1.5">
          <label htmlFor="listen-port" className="block text-sm font-medium">
            Transfer Port (takes effect on restart)
          </label>
          <input
            id="listen-port"
            type="number"
            min={1024}
            max={65535}
            value={form.listenPort}
            onChange={(e) =>
              setForm({
                ...form,
                listenPort: Number(e.target.value) || 53318,
              })
            }
            className="w-full px-3 py-2 rounded-lg border text-sm"
            style={{
              backgroundColor: "var(--bg-canvas)",
              borderColor: "var(--border-subtle)",
            }}
          />
        </div>
      </div>

      <label className="flex items-center gap-2.5 text-sm cursor-pointer">
        <input
          type="checkbox"
          checked={form.launchAtLogin}
          onChange={(e) => setForm({ ...form, launchAtLogin: e.target.checked })}
          className="w-4 h-4"
        />
        <span>Launch Argo in the system tray when signing in to Windows</span>
      </label>

      <label className="flex items-center gap-2.5 text-sm cursor-pointer">
        <input
          type="checkbox"
          checked={form.clipboardSyncEnabled}
          onChange={(e) =>
            setForm({ ...form, clipboardSyncEnabled: e.target.checked })
          }
          className="w-4 h-4"
        />
        <span>Automatically synchronize clipboard with paired devices</span>
      </label>

      {localInfo && (
        <div
          className="rounded-xl p-3 text-xs space-y-1 font-mono"
          style={{
            backgroundColor: "var(--bg-elevated)",
            color: "var(--text-muted)",
          }}
        >
          <div>Device ID: {localInfo.displayId}</div>
          <div className="truncate">Cert SHA/BLAKE3 FP: {localInfo.certFp}</div>
        </div>
      )}

      <div
        className="rounded-xl border p-4 flex flex-wrap items-center justify-between gap-3"
        style={{
          backgroundColor: "var(--bg-canvas)",
          borderColor: "var(--border-subtle)",
        }}
      >
        <div className="space-y-0.5 text-sm">
          <div className="font-medium">App Updates (v{appVersion})</div>
          <div className="text-xs" style={{ color: "var(--text-muted)" }}>
            {updateStatusText ??
              "Updates are fetched from GitHub Releases and verified with Ed25519 signatures."}
          </div>
        </div>

        <div className="flex items-center gap-2">
          <button
            type="button"
            disabled={checkingUpdate || installingUpdate}
            onClick={onCheckUpdates}
            className="px-3 py-1.5 rounded-lg border text-xs font-medium hover:bg-black/5 dark:hover:bg-white/5 disabled:opacity-50 cursor-pointer"
            style={{ borderColor: "var(--border-subtle)" }}
          >
            {checkingUpdate ? "Checking..." : "Check for Updates"}
          </button>
          {availableUpdate && (
            <button
              type="button"
              disabled={installingUpdate}
              onClick={onInstallUpdate}
              className="px-3 py-1.5 rounded-lg text-xs font-medium text-white bg-emerald-600 hover:bg-emerald-500 disabled:opacity-50 cursor-pointer"
            >
              {installingUpdate
                ? updateProgress !== null
                  ? `Installing (${updateProgress}%)...`
                  : "Installing..."
                : `Install v${availableUpdate.version}`}
            </button>
          )}
        </div>
      </div>

      <div className="flex justify-end">
        <button
          type="submit"
          disabled={saving}
          className="px-4 py-2 rounded-lg text-sm font-medium text-white disabled:opacity-50 cursor-pointer"
          style={{ backgroundColor: "var(--brand-accent)" }}
        >
          {saving ? "Saving..." : "Save Settings"}
        </button>
      </div>
    </form>
  );
}
