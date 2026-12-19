import { Check, Clipboard, Copy, Plus, Laptop, FolderSync, History, Settings } from "lucide-react";
import { useState } from "react";
import type { LocalDeviceInfo } from "../types/argo";

export type AppTab = "devices" | "files" | "clipboard" | "history" | "settings";

interface HeaderProps {
  localInfo: LocalDeviceInfo | null;
  activeTab: AppTab;
  hasActiveBrowse: boolean;
  clipboardSyncEnabled: boolean;
  onTabChange: (tab: AppTab) => void;
  onAddByIp: () => void;
}

export function Header({
  localInfo,
  activeTab,
  hasActiveBrowse,
  clipboardSyncEnabled,
  onTabChange,
  onAddByIp,
}: HeaderProps) {
  const [copied, setCopied] = useState(false);

  const copyId = async () => {
    if (!localInfo) return;
    await navigator.clipboard.writeText(localInfo.displayId);
    setCopied(true);
    window.setTimeout(() => setCopied(false), 1800);
  };

  return (
    <header
      className="flex flex-wrap items-center justify-between gap-4 px-5 py-3.5 border-b"
      style={{
        backgroundColor: "var(--bg-surface)",
        borderColor: "var(--border-subtle)",
      }}
    >
      <div className="flex items-center gap-3">
        <div
          className="w-9 h-9 rounded-xl flex items-center justify-center font-bold text-white shadow-sm"
          style={{ backgroundColor: "var(--brand-accent)" }}
          aria-hidden="true"
        >
          A
        </div>
        <div>
          <div className="flex items-center gap-2">
            <span className="font-semibold text-base tracking-tight">Argo</span>
            {localInfo && (
              <span className="inline-flex items-center gap-1.5 text-xs px-2 py-0.5 rounded-full bg-emerald-500/15 text-emerald-600 dark:text-emerald-400 font-medium">
                <span className="w-1.5 h-1.5 rounded-full bg-emerald-500" />
                Port {localInfo.port}
              </span>
            )}
          </div>
          {localInfo && (
            <div className="flex items-center gap-1.5 text-xs" style={{ color: "var(--text-muted)" }}>
              <span>{localInfo.name}</span>
              <span>•</span>
              <button
                type="button"
                onClick={copyId}
                className="inline-flex items-center gap-1 font-mono hover:underline cursor-pointer"
                title="Copy Device ID"
              >
                <span>{localInfo.displayId}</span>
                {copied ? (
                  <Check className="w-3 h-3 text-emerald-500" aria-hidden="true" />
                ) : (
                  <Copy className="w-3 h-3 opacity-75" aria-hidden="true" />
                )}
              </button>
            </div>
          )}
        </div>
      </div>

      <nav className="flex items-center gap-1.5" aria-label="Main navigation">
        {(
          [
            { id: "devices", label: "Devices", Icon: Laptop },
            { id: "files", label: "File Manager", Icon: FolderSync },
            { id: "clipboard", label: "Clipboard", Icon: Clipboard },
            { id: "history", label: "History", Icon: History },
            { id: "settings", label: "Settings", Icon: Settings },
          ] as const
        ).map(({ id, label, Icon }) => {
          const active = activeTab === id;
          return (
            <button
              key={id}
              type="button"
              onClick={() => onTabChange(id)}
              aria-current={active ? "page" : undefined}
              className={`inline-flex items-center gap-1.5 px-3 py-1.5 rounded-lg text-sm font-medium transition-colors cursor-pointer ${
                active
                  ? "text-white shadow-xs"
                  : "hover:bg-black/5 dark:hover:bg-white/5"
              }`}
              style={
                active
                  ? { backgroundColor: "var(--brand-accent)" }
                  : { color: "var(--text-primary)" }
              }
            >
              <Icon className="w-4 h-4" aria-hidden="true" />
              <span>{label}</span>
              {id === "files" && hasActiveBrowse && (
                <span
                  className={`w-2 h-2 rounded-full ${
                    active ? "bg-emerald-300" : "bg-emerald-500"
                  }`}
                  aria-label="Connected"
                />
              )}
              {id === "clipboard" && clipboardSyncEnabled && (
                <span
                  className={`w-2 h-2 rounded-full ${
                    active ? "bg-emerald-300" : "bg-emerald-500"
                  }`}
                  aria-label="Clipboard sync enabled"
                />
              )}
            </button>
          );
        })}

        <div
          className="h-5 w-px mx-1"
          style={{ backgroundColor: "var(--border-subtle)" }}
          aria-hidden="true"
        />

        <button
          type="button"
          onClick={onAddByIp}
          className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-lg text-sm font-medium border hover:bg-black/5 dark:hover:bg-white/5 cursor-pointer"
          style={{ borderColor: "var(--border-subtle)" }}
        >
          <Plus className="w-4 h-4" aria-hidden="true" />
          <span>Add by IP</span>
        </button>
      </nav>
    </header>
  );
}
