import { useEffect, useMemo, useRef, useState, type KeyboardEvent, type MouseEvent } from "react";
import { listLocal, listRemote, searchFiles, stopSearch, type Entry, type Listing, type SearchEnd } from "./api";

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

export function size(bytes: number) {
  const units = ["Bytes", "KB", "MB", "GB", "TB"];
  let i = 0;
  while (bytes >= 1000 && i < units.length - 1) { bytes /= 1000; i++; }
  return `${bytes.toLocaleString("de-CH", { maximumFractionDigits: i > 1 && bytes < 100 ? 1 : 0 })} ${units[i]}`;
}
const day = (s: number | null) => (s ? new Date(s * 1000).toLocaleDateString("de-CH", { day: "2-digit", month: "2-digit", year: "numeric" }) : "");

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
  const [menu, setMenu] = useState<{ x: number; y: number; path: string } | null>(null);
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
  function openMenu(e: MouseEvent, target: string) {
    e.preventDefault();
    // Mit der Menütaste der Tastatur gibt es keine Mausposition.
    const box = e.currentTarget.getBoundingClientRect();
    const [x, y] = e.clientX || e.clientY ? [e.clientX, e.clientY] : [box.left, box.bottom];
    setMenu({ path: target, x: Math.max(8, Math.min(x, innerWidth - 300)), y: Math.max(8, Math.min(y, innerHeight - 150)) });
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
      <div className="pins" role="group" aria-label={`Schnellzugriff auf ${title}`}>
        {pins.map((p) => (
          <button key={p} title={pretty(p)} disabled={disabled} onClick={() => onOpen(p)} onContextMenu={(e) => openMenu(e, p)}><Folder />{lastPart(p)}</button>
        ))}
        {!pins.length && <span>Rechtsklick auf einen Ordner, um ihn hier als Schnellzugriff abzulegen.</span>}
      </div>

      <div className="path">
        <button className="up" aria-label="Eine Ebene höher" title="Eine Ebene höher" disabled={disabled || list?.parent == null} onClick={() => onOpen(list!.parent)}>
          <svg width="20" height="20" viewBox="0 0 20 20" aria-hidden="true"><path d="M10 17V4M4 10l6-6 6 6" fill="none" stroke="currentColor" strokeWidth="2.4" strokeLinecap="round" strokeLinejoin="round" /></svg>
        </button>
        <div className="combo">
          <input aria-label={`Pfad auf ${title}`} role="combobox" aria-expanded={hints.length > 0} aria-controls={`hints-${side}`} autoComplete="off" autoCapitalize="none" spellCheck={false}
            placeholder={drives ? "Laufwerke" : ""} disabled={disabled} value={draft} onChange={(e) => type(e.target.value)} onKeyDown={key}
            onBlur={() => { typing.current++; setHints([]); }} />
          {hints.length > 0 && <ul id={`hints-${side}`} role="listbox">
            {hints.map((h, i) => <li key={h} role="option" aria-selected={i === active} onMouseDown={(e) => { e.preventDefault(); go(h); }}>{h}</li>)}
          </ul>}
        </div>
        <button disabled={disabled} onClick={() => go(draft)}>Öffnen</button>
      </div>
      {error && <p className="warn" role="alert">{error} <button className="link" onClick={() => onOpen(null)}>Zum Startordner</button></p>}

      <div className="find">
        <input type="search" aria-label={`Suchen auf ${title}`} placeholder="Datei oder Ordner suchen" value={query} disabled={!list} onChange={(e) => setQuery(e.target.value)} />
        <label className="check"><input type="checkbox" checked={deep} onChange={() => setDeep(!deep)} />Auch in Unterordnern</label>
      </div>

      <div className="table">
        <table>
          <thead><tr>{header("name", "Name")}{header("size", "Grösse")}{header("modified", "Geändert")}</tr></thead>
          <tbody>
            {shown.map((r) => {
              const on = picked.some((p) => samePick(p, r));
              const where = r.dir === path ? "" : `in ${pretty(r.dir).slice(pretty(path).length).replace(/^[\\/]/, "")}`;
              return (
                <tr key={join(r.dir, r.name)} className={on ? "on" : ""}>
                  <th scope="row"><div>
                    {!drives && <input type="checkbox" aria-label={`${r.name} auswählen`} disabled={disabled} checked={on} onChange={() => onPick({ dir: r.dir, name: r.name, isDir: r.isDir, size: r.size })} />}
                    {r.isDir ? (
                      <button className="name" disabled={disabled} onClick={() => onOpen(join(r.dir, r.name))} onContextMenu={(e) => openMenu(e, join(r.dir, r.name))}><Folder /><span>{r.name}{where && <small>{where}</small>}</span></button>
                    ) : (
                      <div className="name" onClick={() => !disabled && onPick({ dir: r.dir, name: r.name, isDir: false, size: r.size })}>
                        <svg width="20" height="18" viewBox="0 0 20 18" aria-hidden="true"><path d="M5 1h7l4 4v12H5z" fill="none" stroke="#5f6d77" strokeWidth="1.8" strokeLinejoin="round" /></svg>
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
        {list && !rows.length && <p className="muted">{searching ? "Wird gesucht …" : text ? `Nichts gefunden für «${text}».` : "Dieser Ordner ist leer."}</p>}
      </div>
      <div className="muted" role="status">
        {!list ? "" : <>
          {text ? `${rows.length} Treffer` : rows.length === 1 ? "1 Eintrag" : `${rows.length} Einträge`}
          {searching && rows.length > 0 && ", es wird weiter gesucht …"}
          {rows.length > MAX_ROWS && `, die ersten ${MAX_ROWS} werden angezeigt`}
          {found?.capped && ". Es gibt noch mehr, schreib mehr vom Namen"}
          {!!found?.denied && `. ${found.denied === 1 ? "1 Ordner war" : `${found.denied} Ordner waren`} nicht lesbar`}
        </>}
        {searching && <button className="link" onClick={() => { stopSearch(remote); setSearching(false); }}>Suche stoppen</button>}
      </div>

      {menu && (
        <div className="menu" role="menu" ref={menuRef} aria-label={lastPart(menu.path)} style={{ left: menu.x, top: menu.y }}>
          <div>{lastPart(menu.path)}</div>
          <button role="menuitem" onClick={() => { setMenu(null); onOpen(menu.path); }}>Öffnen</button>
          <button role="menuitem" onClick={() => { setMenu(null); onPins(pins.includes(menu.path) ? pins.filter((p) => p !== menu.path) : [...pins, menu.path]); }}>
            {pins.includes(menu.path) ? "Aus Schnellzugriff entfernen" : "Zum Schnellzugriff hinzufügen"}
          </button>
        </div>
      )}
    </section>
  );
}

const Folder = () => <svg width="20" height="16" viewBox="0 0 20 16" aria-hidden="true"><path d="M1 3a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H3a2 2 0 0 1-2-2z" fill="#0b5c4c" /></svg>;
