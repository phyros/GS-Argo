import {
  useEffect,
  useMemo,
  useState,
  type DragEvent,
  type FormEvent,
  type MouseEvent,
} from "react";
import {
  ArrowDown,
  ArrowLeft,
  ArrowRight,
  ArrowUp,
  ChevronRight,
  File,
  Folder,
  FolderPlus,
  HardDrive,
  Pencil,
  RefreshCw,
  Trash2,
} from "lucide-react";
import { formatBytes } from "../lib/tauri";
import type { BrowseRootsResponse, FsEntry } from "../types/argo";

export type PaneSide = "local" | "remote";
type SortColumn = "name" | "size" | "mtime";
type SortDirection = "ascending" | "descending";

const PANE_DRAG_MIME = "application/x-argo-pane-items";
const collator = new Intl.Collator(undefined, {
  numeric: true,
  sensitivity: "base",
});

interface FilePaneProps {
  side: PaneSide;
  title: string;
  connected: boolean;
  loading: boolean;
  currentPath: string;
  parentPath: string | null;
  roots: BrowseRootsResponse | null;
  entries: FsEntry[];
  selectedPaths: string[];
  explorerDragOver?: boolean;
  onSelectPaths: (paths: string[]) => void;
  onNavigate: (path: string) => void;
  onRefresh: () => void;
  onNewFolder: () => void;
  onRename: (entry: FsEntry) => void;
  onDelete: (entries: FsEntry[]) => void;
  onTransferAction: (paths: string[], targetDir?: string) => void;
  onDropFromOppositePane: (paths: string[], targetDir?: string) => void;
}

export function FilePane({
  side,
  title,
  connected,
  loading,
  currentPath,
  parentPath,
  roots,
  entries,
  selectedPaths,
  explorerDragOver = false,
  onSelectPaths,
  onNavigate,
  onRefresh,
  onNewFolder,
  onRename,
  onDelete,
  onTransferAction,
  onDropFromOppositePane,
}: FilePaneProps) {
  const [pathInput, setPathInput] = useState(currentPath);
  const [filterText, setFilterText] = useState("");
  const [sortCol, setSortCol] = useState<SortColumn>("name");
  const [sortDir, setSortDir] = useState<SortDirection>("ascending");
  const [sortAnnouncement, setSortAnnouncement] = useState("");
  const [lastAnchorIdx, setLastAnchorIdx] = useState<number | null>(null);
  const [paneDragOver, setPaneDragOver] = useState(false);
  const [hoverFolderPath, setHoverFolderPath] = useState<string | null>(null);

  useEffect(() => {
    setPathInput(currentPath);
  }, [currentPath]);

  const selectedSet = useMemo(() => new Set(selectedPaths), [selectedPaths]);

  const sortedEntries = useMemo(() => {
    const q = filterText.trim().toLowerCase();
    const filtered = q
      ? entries.filter((e) => e.name.toLowerCase().includes(q))
      : [...entries];

    const factor = sortDir === "ascending" ? 1 : -1;
    filtered.sort((a, b) => {
      // Keep folders grouped ahead of files when sorting by name
      if (a.isDir !== b.isDir) {
        return a.isDir ? -1 : 1;
      }
      if (sortCol === "size") {
        const diff = a.size - b.size;
        return diff !== 0 ? diff * factor : collator.compare(a.name, b.name);
      }
      if (sortCol === "mtime") {
        const diff = (a.mtime ?? 0) - (b.mtime ?? 0);
        return diff !== 0 ? diff * factor : collator.compare(a.name, b.name);
      }
      return collator.compare(a.name, b.name) * factor;
    });
    return filtered;
  }, [entries, filterText, sortCol, sortDir]);

  const selectedEntries = useMemo(
    () => sortedEntries.filter((e) => selectedSet.has(e.path)),
    [sortedEntries, selectedSet]
  );

  const canModifyCurrentDir = connected && currentPath.trim().length > 0;
  const allChecked =
    sortedEntries.length > 0 && selectedEntries.length === sortedEntries.length;

  const handleSort = (col: SortColumn, label: string) => {
    const nextDir: SortDirection =
      sortCol === col && sortDir === "ascending" ? "descending" : "ascending";
    setSortCol(col);
    setSortDir(nextDir);
    setSortAnnouncement(
      `Sorted by ${label}, ${nextDir}, ${sortedEntries.length} rows`
    );
  };

  const handleRowClick = (
    idx: number,
    entry: FsEntry,
    e: MouseEvent<HTMLTableRowElement>
  ) => {
    if (e.shiftKey && lastAnchorIdx !== null) {
      const start = Math.min(lastAnchorIdx, idx);
      const end = Math.max(lastAnchorIdx, idx);
      const range = sortedEntries.slice(start, end + 1).map((r) => r.path);
      onSelectPaths(range);
    } else if (e.ctrlKey || e.metaKey) {
      if (selectedSet.has(entry.path)) {
        onSelectPaths(selectedPaths.filter((p) => p !== entry.path));
      } else {
        onSelectPaths([...selectedPaths, entry.path]);
      }
      setLastAnchorIdx(idx);
    } else {
      onSelectPaths([entry.path]);
      setLastAnchorIdx(idx);
    }
  };

  const toggleSelectAll = () => {
    if (allChecked) {
      onSelectPaths([]);
    } else {
      onSelectPaths(sortedEntries.map((e) => e.path));
    }
  };

  const handlePathSubmit = (e: FormEvent) => {
    e.preventDefault();
    if (!connected) return;
    onNavigate(pathInput.trim());
  };

  const handleRowDragStart = (entry: FsEntry, e: DragEvent<HTMLTableRowElement>) => {
    if (!connected) return;
    const paths = selectedSet.has(entry.path) ? selectedPaths : [entry.path];
    if (!selectedSet.has(entry.path)) {
      onSelectPaths(paths);
    }
    e.dataTransfer.setData(
      PANE_DRAG_MIME,
      JSON.stringify({ side, paths })
    );
    e.dataTransfer.effectAllowed = "copy";
  };

  const parseOppositeDrop = (
    e: DragEvent<HTMLElement>
  ): string[] | null => {
    const raw = e.dataTransfer.getData(PANE_DRAG_MIME);
    if (!raw) return null;
    try {
      const parsed = JSON.parse(raw) as { side: PaneSide; paths: string[] };
      if (parsed.side !== side && Array.isArray(parsed.paths) && parsed.paths.length > 0) {
        return parsed.paths;
      }
    } catch {
      return null;
    }
    return null;
  };

  const handlePaneDragOver = (e: DragEvent<HTMLDivElement>) => {
    if (!connected) return;
    if (e.dataTransfer.types.includes(PANE_DRAG_MIME)) {
      e.preventDefault();
      e.dataTransfer.dropEffect = "copy";
      setPaneDragOver(true);
    }
  };

  const handlePaneDrop = (e: DragEvent<HTMLDivElement>) => {
    setPaneDragOver(false);
    setHoverFolderPath(null);
    if (!connected) return;
    const paths = parseOppositeDrop(e);
    if (paths) {
      e.preventDefault();
      onDropFromOppositePane(paths);
    }
  };

  const breadcrumbs = useMemo(() => {
    if (!currentPath) return [];
    const sep = roots?.separator || "\\";
    // Handle Windows drive prefix like "C:\Users\Alice"
    if (/^[A-Za-z]:/.test(currentPath)) {
      const drive = currentPath.slice(0, 3);
      const rest = currentPath.slice(3).split(/[\\/]+/).filter(Boolean);
      const items = [{ label: drive, path: drive }];
      let acc = drive;
      for (const part of rest) {
        acc = acc.endsWith("\\") ? `${acc}${part}` : `${acc}\\${part}`;
        items.push({ label: part, path: acc });
      }
      return items;
    }
    const parts = currentPath.split("/").filter(Boolean);
    const items = [{ label: "/", path: "/" }];
    let acc = "";
    for (const part of parts) {
      acc = `${acc}${sep === "/" ? "/" : "/"}${part}`;
      items.push({ label: part, path: acc });
    }
    return items;
  }, [currentPath, roots]);

  const highlightDrop = paneDragOver || explorerDragOver;

  return (
    <section
      data-drop-zone={side}
      onDragOver={handlePaneDragOver}
      onDragLeave={() => {
        setPaneDragOver(false);
        setHoverFolderPath(null);
      }}
      onDrop={handlePaneDrop}
      aria-label={`${title} file browser`}
      className={`rounded-2xl border flex flex-col min-h-[470px] h-[calc(100vh-230px)] overflow-hidden transition-all ${
        highlightDrop ? "ring-2" : ""
      }`}
      style={{
        backgroundColor: "var(--bg-surface)",
        borderColor: highlightDrop ? "var(--brand-accent)" : "var(--border-subtle)",
      }}
    >
      {/* Pane Header */}
      <div
        className="px-3.5 py-2.5 border-b flex items-center justify-between gap-2"
        style={{
          backgroundColor: "var(--bg-elevated)",
          borderColor: "var(--border-subtle)",
        }}
      >
        <div className="flex items-center gap-2 min-w-0">
          <HardDrive
            className="w-4 h-4 shrink-0"
            style={{ color: "var(--brand-accent)" }}
            aria-hidden="true"
          />
          <h2 className="text-sm font-semibold truncate m-0">{title}</h2>
        </div>

        <button
          type="button"
          disabled={!connected || selectedEntries.length === 0 || !canModifyCurrentDir}
          onClick={() => onTransferAction(selectedEntries.map((e) => e.path))}
          className="inline-flex items-center gap-1.5 px-3 py-1 rounded-lg text-xs font-medium text-white disabled:opacity-40 cursor-pointer disabled:cursor-not-allowed shrink-0"
          style={{ backgroundColor: "var(--brand-accent)" }}
        >
          {side === "local" ? (
            <>
              <span>Upload</span>
              <ArrowRight className="w-3.5 h-3.5" aria-hidden="true" />
            </>
          ) : (
            <>
              <ArrowLeft className="w-3.5 h-3.5" aria-hidden="true" />
              <span>Download</span>
            </>
          )}
        </button>
      </div>

      {/* Quick-jump shortcuts */}
      {connected && (
        <div
          className="px-3 py-1.5 border-b flex items-center gap-1.5 overflow-x-auto text-xs"
          style={{ borderColor: "var(--border-subtle)" }}
        >
          <button
            type="button"
            onClick={() => onNavigate("")}
            className={`px-2 py-0.5 rounded-md border shrink-0 cursor-pointer ${
              currentPath === "" ? "font-semibold" : "opacity-80 hover:opacity-100"
            }`}
            style={{
              borderColor: "var(--border-subtle)",
              backgroundColor:
                currentPath === "" ? "var(--bg-elevated)" : "transparent",
            }}
          >
            Drives
          </button>
          {roots?.shortcuts.map((sc) => (
            <button
              key={sc.path}
              type="button"
              onClick={() => onNavigate(sc.path)}
              className={`px-2 py-0.5 rounded-md border shrink-0 cursor-pointer ${
                currentPath === sc.path
                  ? "font-semibold"
                  : "opacity-80 hover:opacity-100"
              }`}
              style={{
                borderColor: "var(--border-subtle)",
                backgroundColor:
                  currentPath === sc.path ? "var(--bg-elevated)" : "transparent",
              }}
            >
              {sc.label}
            </button>
          ))}
        </div>
      )}

      {/* Path & Action Toolbar */}
      <div
        className="px-3 py-2 border-b space-y-2"
        style={{ borderColor: "var(--border-subtle)" }}
      >
        <form onSubmit={handlePathSubmit} className="flex items-center gap-1.5">
          <button
            type="button"
            disabled={!connected || parentPath === null}
            onClick={() => {
              if (parentPath !== null) onNavigate(parentPath);
            }}
            aria-label="Go up one folder"
            className="p-1.5 rounded-lg border disabled:opacity-40 hover:bg-black/5 dark:hover:bg-white/5 cursor-pointer disabled:cursor-not-allowed"
            style={{ borderColor: "var(--border-subtle)" }}
          >
            <ArrowUp className="w-3.5 h-3.5" aria-hidden="true" />
          </button>
          <button
            type="button"
            disabled={!connected || loading}
            onClick={onRefresh}
            aria-label="Refresh directory"
            className="p-1.5 rounded-lg border disabled:opacity-40 hover:bg-black/5 dark:hover:bg-white/5 cursor-pointer disabled:cursor-not-allowed"
            style={{ borderColor: "var(--border-subtle)" }}
          >
            <RefreshCw
              className={`w-3.5 h-3.5 ${loading ? "animate-spin" : ""}`}
              aria-hidden="true"
            />
          </button>
          <input
            type="text"
            disabled={!connected}
            aria-label={`${title} path`}
            placeholder="Drives"
            value={pathInput}
            onChange={(e) => setPathInput(e.target.value)}
            className="flex-1 min-w-0 px-2.5 py-1 rounded-lg border text-xs font-mono"
            style={{
              backgroundColor: "var(--bg-canvas)",
              borderColor: "var(--border-subtle)",
            }}
          />
        </form>

        {/* Breadcrumbs + Actions */}
        <div className="flex items-center justify-between gap-2 flex-wrap">
          <div className="flex items-center gap-0.5 text-xs overflow-x-auto min-w-0">
            {breadcrumbs.map((bc, i) => (
              <span key={bc.path} className="inline-flex items-center shrink-0">
                {i > 0 && (
                  <ChevronRight
                    className="w-3 h-3 opacity-50 mx-0.5"
                    aria-hidden="true"
                  />
                )}
                <button
                  type="button"
                  onClick={() => onNavigate(bc.path)}
                  className="px-1 py-0.5 rounded hover:underline cursor-pointer"
                  style={{ color: "var(--text-muted)" }}
                >
                  {bc.label}
                </button>
              </span>
            ))}
          </div>

          <div className="flex items-center gap-1 shrink-0">
            <input
              type="search"
              disabled={!connected}
              placeholder="Filter..."
              aria-label={`Filter ${title}`}
              value={filterText}
              onChange={(e) => setFilterText(e.target.value)}
              className="w-24 px-2 py-1 rounded-md border text-xs"
              style={{
                backgroundColor: "var(--bg-canvas)",
                borderColor: "var(--border-subtle)",
              }}
            />
            <button
              type="button"
              disabled={!canModifyCurrentDir}
              onClick={onNewFolder}
              title="New Folder"
              aria-label="New folder"
              className="p-1.5 rounded-md border disabled:opacity-40 hover:bg-black/5 dark:hover:bg-white/5 cursor-pointer disabled:cursor-not-allowed"
              style={{ borderColor: "var(--border-subtle)" }}
            >
              <FolderPlus className="w-3.5 h-3.5" aria-hidden="true" />
            </button>
            <button
              type="button"
              disabled={!canModifyCurrentDir || selectedEntries.length !== 1}
              onClick={() => onRename(selectedEntries[0])}
              title="Rename selected"
              aria-label="Rename selected item"
              className="p-1.5 rounded-md border disabled:opacity-40 hover:bg-black/5 dark:hover:bg-white/5 cursor-pointer disabled:cursor-not-allowed"
              style={{ borderColor: "var(--border-subtle)" }}
            >
              <Pencil className="w-3.5 h-3.5" aria-hidden="true" />
            </button>
            <button
              type="button"
              disabled={!canModifyCurrentDir || selectedEntries.length === 0}
              onClick={() => onDelete(selectedEntries)}
              title="Delete selected"
              aria-label="Delete selected items"
              className="p-1.5 rounded-md border disabled:opacity-40 hover:bg-rose-500/10 text-rose-500 cursor-pointer disabled:cursor-not-allowed"
              style={{ borderColor: "var(--border-subtle)" }}
            >
              <Trash2 className="w-3.5 h-3.5" aria-hidden="true" />
            </button>
          </div>
        </div>
      </div>

      {/* Table Body */}
      {!connected ? (
        <div
          className="flex-1 flex items-center justify-center p-8 text-center text-sm"
          style={{ color: "var(--text-muted)" }}
        >
          Connect to a paired online device above to browse and transfer files both ways.
        </div>
      ) : (
        <div className="flex-1 overflow-auto relative">
          <div role="status" className="inclusively-hidden">
            {sortAnnouncement}
          </div>
          <table className="w-full border-collapse text-xs">
            <caption className="inclusively-hidden">
              {title} directory contents
            </caption>
            <thead
              className="sticky top-0 z-10 border-b text-left"
              style={{
                backgroundColor: "var(--bg-elevated)",
                borderColor: "var(--border-subtle)",
              }}
            >
              <tr>
                <th scope="col" className="w-8 px-2.5 py-2">
                  <input
                    type="checkbox"
                    checked={allChecked}
                    onChange={toggleSelectAll}
                    aria-label={`Select all items in ${title}`}
                  />
                </th>
                <th
                  scope="col"
                  aria-sort={sortCol === "name" ? sortDir : undefined}
                  className="p-0 font-semibold"
                >
                  <button
                    type="button"
                    aria-description="Sortable"
                    onClick={() => handleSort("name", "Name")}
                    className="w-full min-h-[28px] px-2 py-1.5 flex items-center gap-1 text-left cursor-pointer hover:bg-black/5 dark:hover:bg-white/5"
                  >
                    <span>Name</span>
                    {sortCol === "name" &&
                      (sortDir === "ascending" ? (
                        <ArrowUp className="w-3 h-3" aria-hidden="true" />
                      ) : (
                        <ArrowDown className="w-3 h-3" aria-hidden="true" />
                      ))}
                  </button>
                </th>
                <th
                  scope="col"
                  aria-sort={sortCol === "size" ? sortDir : undefined}
                  className="p-0 w-24 font-semibold"
                >
                  <button
                    type="button"
                    aria-description="Sortable"
                    onClick={() => handleSort("size", "Size")}
                    className="w-full min-h-[28px] px-2 py-1.5 flex items-center justify-end gap-1 cursor-pointer hover:bg-black/5 dark:hover:bg-white/5"
                  >
                    <span>Size</span>
                    {sortCol === "size" &&
                      (sortDir === "ascending" ? (
                        <ArrowUp className="w-3 h-3" aria-hidden="true" />
                      ) : (
                        <ArrowDown className="w-3 h-3" aria-hidden="true" />
                      ))}
                  </button>
                </th>
                <th
                  scope="col"
                  aria-sort={sortCol === "mtime" ? sortDir : undefined}
                  className="p-0 w-36 font-semibold hidden sm:table-cell"
                >
                  <button
                    type="button"
                    aria-description="Sortable"
                    onClick={() => handleSort("mtime", "Modified")}
                    className="w-full min-h-[28px] px-2 py-1.5 flex items-center justify-end gap-1 cursor-pointer hover:bg-black/5 dark:hover:bg-white/5"
                  >
                    <span>Modified</span>
                    {sortCol === "mtime" &&
                      (sortDir === "ascending" ? (
                        <ArrowUp className="w-3 h-3" aria-hidden="true" />
                      ) : (
                        <ArrowDown className="w-3 h-3" aria-hidden="true" />
                      ))}
                  </button>
                </th>
              </tr>
            </thead>
            <tbody className="divide-y" style={{ borderColor: "var(--border-subtle)" }}>
              {sortedEntries.length === 0 ? (
                <tr>
                  <td
                    colSpan={4}
                    className="px-4 py-8 text-center"
                    style={{ color: "var(--text-muted)" }}
                  >
                    {loading ? "Loading..." : "This folder is empty."}
                  </td>
                </tr>
              ) : (
                sortedEntries.map((entry, idx) => {
                  const isSelected = selectedSet.has(entry.path);
                  const isFolderDropTarget =
                    entry.isDir && hoverFolderPath === entry.path;

                  return (
                    <tr
                      key={entry.path}
                      draggable={currentPath !== ""}
                      onDragStart={(e) => handleRowDragStart(entry, e)}
                      onDragOver={(e) => {
                        if (
                          entry.isDir &&
                          e.dataTransfer.types.includes(PANE_DRAG_MIME)
                        ) {
                          const raw = e.dataTransfer.getData(PANE_DRAG_MIME);
                          if (!raw || !raw.includes(`"side":"${side}"`)) {
                            e.preventDefault();
                            e.stopPropagation();
                            setHoverFolderPath(entry.path);
                          }
                        }
                      }}
                      onDragLeave={() => {
                        if (hoverFolderPath === entry.path) {
                          setHoverFolderPath(null);
                        }
                      }}
                      onDrop={(e) => {
                        if (!entry.isDir) return;
                        const paths = parseOppositeDrop(e);
                        if (paths) {
                          e.preventDefault();
                          e.stopPropagation();
                          setHoverFolderPath(null);
                          setPaneDragOver(false);
                          onDropFromOppositePane(paths, entry.path);
                        }
                      }}
                      onClick={(e) => handleRowClick(idx, entry, e)}
                      onDoubleClick={() => {
                        if (entry.isDir) {
                          onNavigate(entry.path);
                        }
                      }}
                      className={`select-none cursor-pointer transition-colors ${
                        isSelected
                          ? "bg-blue-500/15"
                          : "hover:bg-black/5 dark:hover:bg-white/5"
                      } ${isFolderDropTarget ? "ring-1 ring-blue-500 bg-blue-500/20" : ""}`}
                    >
                      <td
                        className="px-2.5 py-1.5"
                        onClick={(e) => e.stopPropagation()}
                      >
                        <input
                          type="checkbox"
                          checked={isSelected}
                          aria-label={`Select ${entry.name}`}
                          onChange={(e) => {
                            if (e.target.checked) {
                              onSelectPaths([...selectedPaths, entry.path]);
                            } else {
                              onSelectPaths(
                                selectedPaths.filter((p) => p !== entry.path)
                              );
                            }
                          }}
                        />
                      </td>
                      <td className="px-2 py-1.5 max-w-[180px]">
                        <div className="flex items-center gap-2 min-w-0">
                          {entry.isDir ? (
                            <Folder
                              className="w-4 h-4 shrink-0 text-amber-500"
                              aria-hidden="true"
                            />
                          ) : (
                            <File
                              className="w-4 h-4 shrink-0 opacity-65"
                              aria-hidden="true"
                            />
                          )}
                          <span className="truncate font-medium">
                            {entry.name}
                          </span>
                        </div>
                      </td>
                      <td
                        className="px-2 py-1.5 text-right tabular-nums"
                        style={{ color: "var(--text-muted)" }}
                      >
                        {entry.isDir ? "—" : formatBytes(entry.size)}
                      </td>
                      <td
                        className="px-2 py-1.5 text-right tabular-nums hidden sm:table-cell"
                        style={{ color: "var(--text-muted)" }}
                      >
                        {entry.mtime
                          ? new Date(entry.mtime * 1000).toLocaleDateString()
                          : "—"}
                      </td>
                    </tr>
                  );
                })
              )}
            </tbody>
          </table>
        </div>
      )}

      {/* Footer status */}
      <div
        className="px-3.5 py-1.5 border-t text-xs flex items-center justify-between"
        style={{
          borderColor: "var(--border-subtle)",
          color: "var(--text-muted)",
        }}
      >
        <span>
          {sortedEntries.length} item{sortedEntries.length === 1 ? "" : "s"}
          {selectedEntries.length > 0
            ? ` • ${selectedEntries.length} selected`
            : ""}
        </span>
        <span>
          {side === "local"
            ? "Drag to Remote or click Upload"
            : "Drag to Local or click Download"}
        </span>
      </div>
    </section>
  );
}
