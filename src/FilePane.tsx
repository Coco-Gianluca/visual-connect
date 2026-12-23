import { useEffect, useMemo, useRef, useState, type KeyboardEvent, type MouseEvent } from "react";
import { deleteFiles, listLocal, listRemote, makeFolder, renameFile, searchFiles, stopSearch, type Entry, type Listing, type SearchEnd } from "./api";
import Dialog from "./Dialog";
import { locale, size, t } from "./i18n";

export type Side = "local" | "remote";
export interface Pick { dir: string; name: string; isDir: boolean; size: number }
interface Row extends Entry { dir: string }
type Sort = "name" | "size" | "modified";

interface Props {
  title: string; side: Side; deviceId: string; list: Listing | null; error: string; picked: Pick[]; pins: string[];
  showHidden: boolean; disabled: boolean;
  onOpen: (path: string | null) => void; onPick: (pick: Pick) => void; onPins: (pins: string[]) => void;
}

/** Mehr Zeilen auf einmal machen die Liste träge. Die Suche findet auch den Rest. */
const MAX_ROWS = 1000;

const day = (s: number | null) => (s ? new Date(s * 1000).toLocaleDateString(locale(), { day: "2-digit", month: "2-digit", year: "numeric" }) : "");

/** «/C:/Users» heisst für Menschen «C:/Users». */
export const pretty = (path: string) => path.replace(/^\/(?=[A-Za-z]:)/, "");
const separator = (path: string) => (path.includes("\\") ? "\\" : "/");
export function join(dir: string, name: string) {
  if (!dir) return name;
  const sep = separator(dir);
  return dir.endsWith(sep) ? dir + name : dir + sep + name;
}
const lastPart = (path: string) => pretty(path).split(/[\\/]/).filter(Boolean).pop() ?? path;
export const samePick = (a: { dir: string; name: string }, b: { dir: string; name: string }) => a.dir === b.dir && a.name === b.name;

export default function FilePane({ title, side, deviceId, list, error, picked, pins, showHidden, disabled, onOpen, onPick, onPins }: Props) {
  const [draft, setDraft] = useState("");
  const [hints, setHints] = useState<string[]>([]);
  const [active, setActive] = useState(-1);
  const [query, setQuery] = useState("");
  const [deep, setDeep] = useState(true);
  const [hits, setHits] = useState<Row[]>([]);
  const [searching, setSearching] = useState(false);
  const [found, setFound] = useState<SearchEnd | null>(null);
  const [sort, setSort] = useState<{ by: Sort; down: boolean }>({ by: "name", down: false });
  const [menu, setMenu] = useState<{ x: number; y: number; path: string; row: Row | null } | null>(null);
  const [ask, setAsk] = useState<{ kind: "new" } | { kind: "rename" | "delete"; row: Row } | null>(null);
  const menuRef = useRef<HTMLDivElement>(null);
  const typing = useRef(0);

  const path = list?.path ?? "";
  const drives = !!list && path === "";
  const text = query.trim();
  const searchDeep = !!text && deep && !drives;
  const remote = side === "remote";

  useEffect(() => { setDraft(pretty(path)); setHints([]); setQuery(""); }, [list]);

  // ---------- Pfad eintippen ----------
  function type(value: string) {
    setDraft(value);
    setActive(-1);
    const mine = ++typing.current;
    const cut = Math.max(value.lastIndexOf("/"), value.lastIndexOf("\\"));
    if (cut < 0) return setHints([]);
    setTimeout(async () => {
      if (mine !== typing.current) return;
      const parent = value.slice(0, cut + 1);
      const start = value.slice(cut + 1).toLowerCase();
      try {
        const l = remote ? await listRemote(deviceId, parent) : await listLocal(parent);
        if (mine !== typing.current) return;
        setHints(l.entries.filter((e) => e.isDir && (!e.hidden || start.startsWith(".")) && e.name.toLowerCase().startsWith(start))
          .slice(0, 8).map((e) => parent + e.name));
      } catch { if (mine === typing.current) setHints([]); }
    }, 200);
  }
  function go(value: string) {
    typing.current++;
    setHints([]);
    if (value.trim()) onOpen(value);
  }
  function key(e: KeyboardEvent) {
    if (e.key === "Enter") { e.preventDefault(); go(hints[active] ?? draft); }
    else if (e.key === "Escape") { typing.current++; setHints([]); }
    else if (hints.length && (e.key === "ArrowDown" || e.key === "ArrowUp")) {
      e.preventDefault();
      setActive((a) => (a + (e.key === "ArrowDown" ? 1 : -1) + hints.length + (a < 0 && e.key === "ArrowUp" ? 1 : 0)) % hints.length);
    }
  }

  // ---------- Suchen ----------
  useEffect(() => {
    setHits([]);
    setFound(null);
    if (!searchDeep) return;
    let live = true;
    setSearching(true);
    const timer = setTimeout(() => {
      searchFiles(remote ? deviceId : null, path, text, showHidden, (more) => { if (live) setHits((h) => [...h, ...more]); })
        .then((f) => { if (live) setFound(f); }, () => {})
        .finally(() => { if (live) setSearching(false); });
    }, 300);
    return () => { live = false; clearTimeout(timer); stopSearch(remote); setSearching(false); };
  }, [searchDeep, text, path, showHidden, remote, deviceId]);

  const rows = useMemo(() => {
    const all: Row[] = searchDeep ? hits
      : (list?.entries ?? []).filter((e) => (showHidden || !e.hidden) && e.name.toLowerCase().includes(text.toLowerCase())).map((e) => ({ ...e, dir: path }));
    const value = (r: Row) => (sort.by === "size" ? r.size : r.modified ?? 0);
    return [...all].sort((a, b) => {
      if (a.isDir !== b.isDir) return a.isDir ? -1 : 1;
      const n = sort.by === "name" ? 0 : value(a) - value(b);
      return (n || a.name.localeCompare(b.name, "de", { numeric: true })) * (sort.down ? -1 : 1);
    });
  }, [searchDeep, hits, list, showHidden, text, path, sort]);
  const shown = rows.slice(0, MAX_ROWS);

  // ---------- Schnellzugriff ----------
  function openMenu(e: MouseEvent, target: string, row: Row | null) {
    e.preventDefault();
    // Mit der Menütaste der Tastatur gibt es keine Mausposition.
    const box = e.currentTarget.getBoundingClientRect();
    const [x, y] = e.clientX || e.clientY ? [e.clientX, e.clientY] : [box.left, box.bottom];
    setMenu({ path: target, row, x: Math.max(8, Math.min(x, innerWidth - 300)), y: Math.max(8, Math.min(y, innerHeight - 250)) });
  }
  useEffect(() => {
    if (!menu) return;
    menuRef.current?.querySelector("button")?.focus();
    const away = (e: Event) => { if (!menuRef.current?.contains(e.target as Node)) setMenu(null); };
    const esc = (e: globalThis.KeyboardEvent) => { if (e.key === "Escape") setMenu(null); };
    document.addEventListener("mousedown", away);
    document.addEventListener("keydown", esc);
    return () => { document.removeEventListener("mousedown", away); document.removeEventListener("keydown", esc); };
  }, [menu]);

  const header = (by: Sort, label: string) => (
    <th scope="col" className={by} aria-sort={sort.by === by ? (sort.down ? "descending" : "ascending") : "none"}>
      <button onClick={() => setSort((s) => ({ by, down: s.by === by ? !s.down : by !== "name" }))}>{label} {sort.by === by ? (sort.down ? "↓" : "↑") : ""}</button>
    </th>
  );

  return (
    <section className={remote ? "pane there" : "pane"} aria-label={title}>
      <h2>{title}</h2>
      <div className="pins" role="group" aria-label={t(`Schnellzugriff auf ${title}`, `Quick access on ${title}`)}>
        {pins.map((p) => (
          <button key={p} title={pretty(p)} disabled={disabled} onClick={() => onOpen(p)} onContextMenu={(e) => openMenu(e, p, null)}><Folder />{lastPart(p)}</button>
        ))}
        {!pins.length && <span>{t("Rechtsklick auf einen Ordner, um ihn hier als Schnellzugriff abzulegen.", "Right-click a folder to add it here as quick access.")}</span>}
      </div>

      <div className="path">
        <button className="up" aria-label={t("Eine Ebene höher", "One level up")} title={t("Eine Ebene höher", "One level up")} disabled={disabled || list?.parent == null} onClick={() => onOpen(list!.parent)}>
          <svg width="20" height="20" viewBox="0 0 20 20" aria-hidden="true"><path d="M10 17V4M4 10l6-6 6 6" fill="none" stroke="currentColor" strokeWidth="2.4" strokeLinecap="round" strokeLinejoin="round" /></svg>
        </button>
        <div className="combo">
          <input aria-label={t(`Pfad auf ${title}`, `Path on ${title}`)} role="combobox" aria-expanded={hints.length > 0} aria-controls={`hints-${side}`} autoComplete="off" autoCapitalize="none" spellCheck={false}
            placeholder={drives ? t("Laufwerke", "Drives") : ""} disabled={disabled} value={draft} onChange={(e) => type(e.target.value)} onKeyDown={key}
            onBlur={() => { typing.current++; setHints([]); }} />
          {hints.length > 0 && <ul id={`hints-${side}`} role="listbox">
            {hints.map((h, i) => <li key={h} role="option" aria-selected={i === active} onMouseDown={(e) => { e.preventDefault(); go(h); }}>{h}</li>)}
          </ul>}
        </div>
        <button disabled={disabled} onClick={() => go(draft)}>{t("Öffnen", "Open")}</button>
      </div>
      {error && <p className="warn" role="alert">{error} <button className="link" onClick={() => onOpen(null)}>{t("Zum Startordner", "To the home folder")}</button></p>}

      <div className="find">
        <input type="search" aria-label={t(`Suchen auf ${title}`, `Search on ${title}`)} placeholder={t("Datei oder Ordner suchen", "Search file or folder")} value={query} disabled={!list} onChange={(e) => setQuery(e.target.value)} />
        <label className="check"><input type="checkbox" checked={deep} onChange={() => setDeep(!deep)} />{t("Auch in Unterordnern", "Include subfolders")}</label>
        <button className="link" disabled={disabled || !list || drives} onClick={() => setAsk({ kind: "new" })}>{t("Neuer Ordner", "New folder")}</button>
      </div>

      <div className="table">
        <table>
          <thead><tr>{header("name", "Name")}{header("size", t("Grösse", "Size"))}{header("modified", t("Geändert", "Modified"))}</tr></thead>
          <tbody>
            {shown.map((r) => {
              const on = picked.some((p) => samePick(p, r));
              const where = r.dir === path ? "" : `in ${pretty(r.dir).slice(pretty(path).length).replace(/^[\\/]/, "")}`;
              return (
                <tr key={join(r.dir, r.name)} className={on ? "on" : ""}>
                  <th scope="row"><div>
                    {!drives && <input type="checkbox" aria-label={t(`${r.name} auswählen`, `Select ${r.name}`)} disabled={disabled} checked={on} onChange={() => onPick({ dir: r.dir, name: r.name, isDir: r.isDir, size: r.size })} />}
                    {r.isDir ? (
                      <button className="name" disabled={disabled} onClick={() => onOpen(join(r.dir, r.name))} onContextMenu={(e) => openMenu(e, join(r.dir, r.name), drives ? null : r)}><Folder /><span>{r.name}{where && <small>{where}</small>}</span></button>
                    ) : (
                      <div className="name" onContextMenu={(e) => { if (!disabled) openMenu(e, join(r.dir, r.name), r); }} onClick={() => !disabled && onPick({ dir: r.dir, name: r.name, isDir: false, size: r.size })}>
                        <svg width="20" height="18" viewBox="0 0 20 18" aria-hidden="true"><path d="M5 1h7l4 4v12H5z" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinejoin="round" /></svg>
                        <span>{r.name}{where && <small>{where}</small>}</span>
                      </div>
                    )}
                  </div></th>
                  <td>{r.isDir ? "" : size(r.size)}</td>
                  <td>{day(r.modified)}</td>
                </tr>
              );
            })}
          </tbody>
        </table>
        {list && !rows.length && <p className="muted">{searching ? t("Wird gesucht …", "Searching …") : text ? t(`Nichts gefunden für «${text}».`, `Nothing found for “${text}”.`) : t("Dieser Ordner ist leer.", "This folder is empty.")}</p>}
      </div>
      <div className="muted" role="status">
        {!list ? "" : <>
          {text ? t(`${rows.length} Treffer`, `${rows.length} found`) : rows.length === 1 ? t("1 Eintrag", "1 item") : t(`${rows.length} Einträge`, `${rows.length} items`)}
          {searching && rows.length > 0 && t(", es wird weiter gesucht …", ", still searching …")}
          {rows.length > MAX_ROWS && t(`, die ersten ${MAX_ROWS} werden angezeigt`, `, showing the first ${MAX_ROWS}`)}
          {found?.capped && t(". Es gibt noch mehr, schreib mehr vom Namen", ". There are more, type more of the name")}
          {!!found?.denied && t(`. ${found.denied === 1 ? "1 Ordner war" : `${found.denied} Ordner waren`} nicht lesbar`, `. ${found.denied === 1 ? "1 folder" : `${found.denied} folders`} could not be read`)}
        </>}
        {searching && <button className="link" onClick={() => { stopSearch(remote); setSearching(false); }}>{t("Suche stoppen", "Stop search")}</button>}
      </div>

      {menu && (
        <div className="menu" role="menu" ref={menuRef} aria-label={lastPart(menu.path)} style={{ left: menu.x, top: menu.y }}>
          <div>{lastPart(menu.path)}</div>
          {menu.row?.isDir !== false && <>
            <button role="menuitem" onClick={() => { setMenu(null); onOpen(menu.path); }}>{t("Öffnen", "Open")}</button>
            <button role="menuitem" onClick={() => { setMenu(null); onPins(pins.includes(menu.path) ? pins.filter((p) => p !== menu.path) : [...pins, menu.path]); }}>
              {pins.includes(menu.path) ? t("Aus Schnellzugriff entfernen", "Remove from quick access") : t("Zum Schnellzugriff hinzufügen", "Add to quick access")}
            </button>
          </>}
          {menu.row && <>
            <button role="menuitem" onClick={() => { setAsk({ kind: "rename", row: menu.row! }); setMenu(null); }}>{t("Umbenennen", "Rename")}</button>
            <button role="menuitem" onClick={() => { setAsk({ kind: "delete", row: menu.row! }); setMenu(null); }}>{t("Löschen", "Delete")}</button>
          </>}
        </div>
      )}
      {ask && <Ask ask={ask} remote={remote} title={title} onClose={() => setAsk(null)} onRun={async (name) => {
        const id = remote ? deviceId : null;
        if (ask.kind === "new") await makeFolder(id, path, name);
        else if (ask.kind === "rename") await renameFile(id, ask.row.dir, ask.row.name, name);
        else await deleteFiles(id, [{ dir: ask.row.dir, name: ask.row.name }]);
        // Ein Schnellzugriff auf einen Ordner, den es so nicht mehr gibt, führt nur noch ins Leere.
        if (ask.kind !== "new") {
          const old = join(ask.row.dir, ask.row.name);
          if (pins.includes(old)) onPins(ask.kind === "delete" ? pins.filter((p) => p !== old) : pins.map((p) => (p === old ? join(ask.row.dir, name.trim()) : p)));
        }
        onOpen(path);
      }} />}
    </section>
  );
}

type Question = { kind: "new" } | { kind: "rename" | "delete"; row: Row };

/** Fragt nach einem Namen oder vor dem Löschen nach. */
function Ask({ ask, remote, title, onRun, onClose }: { ask: Question; remote: boolean; title: string; onRun: (name: string) => Promise<void>; onClose: () => void }) {
  const [name, setName] = useState(ask.kind === "rename" ? ask.row.name : "");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const del = ask.kind === "delete";
  const label = ask.kind === "new" ? t("Neuer Ordner", "New folder") : del ? t(`«${ask.row.name}» löschen?`, `Delete “${ask.row.name}”?`) : t(`«${ask.row.name}» umbenennen`, `Rename “${ask.row.name}”`);
  return (
    <Dialog title={label} onClose={onClose}>
      <form onSubmit={async (e) => {
        e.preventDefault();
        setBusy(true);
        setError("");
        try { await onRun(name); onClose(); } catch (x) { setError(String(x)); setBusy(false); }
      }}>
        {del ? <p>{remote ? t(`Auf ${title} gibt es über diese Verbindung keinen Papierkorb. ${ask.row.isDir ? "Der Ordner wird mit allem darin" : "Die Datei wird"} endgültig gelöscht.`, `There is no trash on ${title} over this connection. The ${ask.row.isDir ? "folder and everything in it" : "file"} will be deleted for good.`)
          : t("Es kommt in den Papierkorb und lässt sich von dort zurückholen.", "It goes to the trash and can be restored from there.")}</p>
          : <label>Name<input required autoFocus value={name} spellCheck={false} onChange={(e) => setName(e.target.value)} /></label>}
        {error && <p className="warn" role="alert">{error}</p>}
        <div className="row">
          <button className={del ? "danger first" : "primary"} disabled={busy}>{busy ? t("Einen Moment …", "One moment …") : del ? remote ? t("Endgültig löschen", "Delete for good") : t("In den Papierkorb", "Move to trash") : ask.kind === "new" ? t("Erstellen", "Create") : t("Umbenennen", "Rename")}</button>
          <button type="button" data-first={del || undefined} disabled={busy} onClick={onClose}>{t("Abbrechen", "Cancel")}</button>
        </div>
      </form>
    </Dialog>
  );
}

const Folder = () => <svg width="20" height="16" viewBox="0 0 20 16" aria-hidden="true"><path d="M1 3a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H3a2 2 0 0 1-2-2z" fill="var(--accent)" /></svg>;
