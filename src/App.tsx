import { useCallback, useDeferredValue, useEffect, useMemo, useRef, useState } from "react";
import { api, errMsg, HelloStatus, Prefs, SyncReport, Vault, VaultTree } from "./api";
import { listen } from "@tauri-apps/api/event";
import { setLanguagePref, translate, useLang, useT } from "./i18n";
import { setThemePref } from "./theme";
import type { HelloMode } from "./helloPolicy";
import { getVersion } from "@tauri-apps/api/app";
import { fetchLatest, isNewer, Release } from "./updates";
import { UpdateDialog } from "./components/UpdateDialog";
import { SyncDialog } from "./components/SyncDialog";
import { WatchDialog } from "./components/WatchDialog";
import { UnlockScreen } from "./components/UnlockScreen";
import { OpenState, VaultList } from "./components/VaultList";
import { VaultBrowser } from "./components/VaultBrowser";
import { VaultForm } from "./components/VaultForm";
import { TemplateDialog } from "./components/TemplateDialog";
import { ScanDialog } from "./components/ScanDialog";
import { SettingsDialog } from "./components/SettingsDialog";
import { Bar, Level, LogLine, LogPanel, now, pad2, StatusLine, ToastItem, Toasts, useCountdown } from "./components/Console";
import { IconX } from "./components/Icons";
import { Modal } from "./components/Modal";
import { Alert } from "./components/ui";

const AUTO_LOCK_MS = 5 * 60 * 1000;
const MIN_OPENING_MS = 900; // que la animación de apertura se perciba aunque el lanzamiento sea instantáneo
const DONE_MS = 2200; // «ABIERTO ✓» y vuelta a normal

const norm = (s: string) => s.normalize("NFD").replace(/\p{Diacritic}/gu, "").toLowerCase();
const sleep = (ms: number) => new Promise((r) => window.setTimeout(r, ms));

type Dialog = null | { kind: "form"; vault: Vault | null } | { kind: "scan"; rescan?: string } | { kind: "settings" } | { kind: "template" } | { kind: "sync"; report: SyncReport } | { kind: "watch" } | { kind: "update"; release: Release };

const Shell = ({ path, children }: { path: string; children: React.ReactNode }) => (
  <div className="win app-win">
    <span className="crt" aria-hidden="true" />
    <Bar path={path} />
    {children}
  </div>
);

/** Botón de la barra de teclas: letra + acción; tooltip con el atajo completo. */
function Key({ k, label, shortcut, pri, onClick }: { k: string; label: string; shortcut?: string; pri?: boolean; onClick: () => void }) {
  return (
    <button className={`k ${pri ? "pri" : ""}`} onClick={onClick}>
      <kbd>{k}</kbd>{label}
      {shortcut && <span className="tip">{shortcut}</span>}
    </button>
  );
}

export default function App() {
  const t = useT();
  const lang = useLang();
  const [phase, setPhase] = useState<"loading" | "locked" | "ready">("loading");
  const [isNew, setIsNew] = useState(false);
  const [vaults, setVaults] = useState<Vault[]>([]);
  const [query, setQuery] = useState("");
  const [dialog, setDialog] = useState<Dialog>(null);
  const [toasts, setToasts] = useState<ToastItem[]>([]);
  const [log, setLog] = useState<LogLine[]>([]);
  const [opening, setOpening] = useState<OpenState>(null);
  const [hello, setHello] = useState<HelloStatus>({ supported: false, enabled: false });
  // Cuándo se pide Windows Hello solo: al arrancar sí; tras bloquear, solo al volver a la app (ver helloPolicy).
  const [helloMode, setHelloMode] = useState<HelloMode>("mount");
  const [prefs, setPrefs] = useState<Prefs>({ shortcut: null, minimizeToTray: false, closeToTray: true, lockOnHide: false, sortByName: false, theme: "system", language: "auto", checkUpdates: false, ignoredUpdate: null, clipboardClearSecs: 15, vaultIdleMinutes: 5, hideFromCapture: true, showVaultIcons: true, sshClient: "console", puttyPath: null });
  // Fila seleccionada: la siguen ↑ ↓ y el ratón; Enter la abre.
  const [cursor, setCursor] = useState(0);
  const [tagFilter, setTagFilter] = useState<string | null>(null);
  // KeePassXC con ruta configurada (si no, se detecta al abrir).
  const [kpConfigured, setKpConfigured] = useState<boolean | null>(null);
  // Vault que se está navegando dentro de la app (en vez de abrirlo en KeePassXC).
  const [restore, setRestore] = useState<Vault | null>(null); // vault que no abre y tiene `.bak`
  const [browse, setBrowse] = useState<{ vault: Vault; tree: VaultTree } | null>(null);
  const deferred = useDeferredValue(query);
  const searchRef = useRef<HTMLInputElement>(null);
  const seq = useRef(0);

  // Las preferencias no son secretas y se leen aunque la app esté bloqueada: así la pantalla de
  // desbloqueo ya sale con el tema y el idioma elegidos.
  const applyPrefs = useCallback((p: Prefs) => {
    setPrefs(p);
    setThemePref(p.theme);
    setLanguagePref(p.language);
  }, []);

  useEffect(() => {
    api.getPrefs().then(applyPrefs).catch(() => {});
  }, [applyPrefs]);

  // El menú de la bandeja lo pinta el sistema: hay que decirle el idioma ya resuelto.
  useEffect(() => {
    api.setTrayLanguage(lang).catch(() => {});
  }, [lang]);

  /** Línea en el panel «registro». */
  const addLog = useCallback((lvl: Level, msg: string) => {
    setLog((l) => [...l, { id: ++seq.current, t: now(), lvl, msg }].slice(-6));
  }, []);

  /** Aviso (y su línea en el registro). Se apilan; éxito 4 s, error 7 s. */
  const showToast = useCallback(
    (msg: string, kind: "ok" | "error" = "ok", extra?: Pick<ToastItem, "detail" | "action">) => {
      const k: "ok" | "err" = kind === "error" ? "err" : "ok";
      setToasts((ts) => [...ts, { id: ++seq.current, kind: k, msg, ...extra }].slice(-3));
      addLog(k, extra?.detail ? `${msg} · ${extra.detail}` : msg);
    },
    [addLog],
  );
  const closeToast = useCallback((id: number) => setToasts((ts) => ts.filter((x) => x.id !== id)), []);

  // Aviso de versión nueva. Se comprueba al desbloquear y cada 24 h mientras la app siga abierta.
  // `checkUpdates` empieza en false hasta leer las preferencias, así que no se consulta nada antes de saber si está permitido.
  const ignoredRef = useRef<string | null>(null);
  ignoredRef.current = prefs.ignoredUpdate;
  const snoozedRef = useRef<string | null>(null); // «Más tarde»: no se repite en esta sesión
  const [appVersion, setAppVersion] = useState("");
  useEffect(() => {
    getVersion().then(setAppVersion).catch(() => {});
  }, []);

  useEffect(() => {
    if (phase !== "ready" || !prefs.checkUpdates || !appVersion) return;
    let stopped = false;
    const check = async () => {
      try {
        const latest = await fetchLatest();
        if (stopped || !isNewer(latest.version, appVersion)) return;
        if (latest.version === ignoredRef.current || latest.version === snoozedRef.current) return;
        // Si el usuario está en medio de algo (un diálogo abierto), no se le interrumpe.
        setDialog((d) => d ?? { kind: "update", release: latest });
      } catch {
        /* sin conexión o GitHub caído: se reintenta en la próxima comprobación */
      }
    };
    check();
    const timer = window.setInterval(check, 24 * 60 * 60 * 1000);
    return () => {
      stopped = true;
      window.clearInterval(timer);
    };
  }, [phase, prefs.checkUpdates, appVersion]);

  // Si el atajo global no se pudo registrar al arrancar (otra aplicación lo usa…), la app no tiene
  // consola donde avisar: se lo decimos al usuario una vez, nada más ver la pantalla principal.
  const shortcutWarned = useRef(false);
  useEffect(() => {
    if (phase !== "ready" || shortcutWarned.current) return;
    shortcutWarned.current = true;
    api
      .shortcutStatus()
      .then((err) => err && showToast(translate("toast.shortcutFailed", { err: errMsg(err) }), "error"))
      .catch(() => {});
  }, [phase, showToast]);

  const refresh = useCallback(async () => setVaults(await api.listVaults()), []);
  const lastCheck = useRef(0);

  // Revisa las carpetas en seguimiento y, si hay cambios, pregunta qué hacer.
  const checkWatched = useCallback(
    async (silent = true) => {
      lastCheck.current = Date.now();
      try {
        const r = await api.checkWatched();
        if (r.new.length || r.missing.length || r.moved.length) setDialog((d) => d ?? { kind: "sync", report: r });
        else if (!silent) showToast(translate("toast.noChanges"));
        if (r.unreachable.length && !silent) showToast(translate("toast.unreachable", { path: r.unreachable[0] }), "error");
      } catch {
        /* bloqueada u otro error transitorio: se reintenta en la siguiente revisión */
      }
    },
    [showToast],
  );

  /** Al entrar en la pantalla principal: lista, registro de arranque y revisión de carpetas. */
  const entering = useRef(false);
  const enter = useCallback(async () => {
    // En desarrollo (React.StrictMode) los efectos se ejecutan dos veces: el registro no debe duplicarse.
    if (entering.current) return;
    entering.current = true;
    window.setTimeout(() => (entering.current = false), 1000);
    const list = await api.listVaults();
    setVaults(list);
    addLog("ok", translate("c.logSession"));
    addLog("ok", translate("c.logLoaded", { n: list.length }));
    try {
      const s = await api.getSettings();
      setKpConfigured(!!s.keepassxcPath);
      addLog(s.keepassxcPath ? "ok" : "info", translate(s.keepassxcPath ? "c.logKp" : "c.logKpAuto"));
    } catch {
      setKpConfigured(null);
    }
    checkWatched();
  }, [addLog, checkWatched]);

  useEffect(() => {
    api.status().then(async (s) => {
      setIsNew(!s.exists);
      if (!s.unlocked) setHello(await api.helloStatus().catch(() => ({ supported: false, enabled: false })));
      setPhase(s.unlocked ? "ready" : "locked");
      if (s.unlocked) enter();
    });
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  // Al volver a la ventana (máx. una vez cada 30 s) se revisan las carpetas en seguimiento.
  useEffect(() => {
    if (phase !== "ready") return;
    const h = () => {
      // El fichero de datos puede estar en OneDrive/Drive y haberlo cambiado otro equipo.
      api.syncData().then(async (changed) => { if (changed) await refresh(); }).catch((e) => showToast(errMsg(e), "error"));
      if (Date.now() - lastCheck.current > 30_000) checkWatched();
    };
    window.addEventListener("focus", h);
    return () => window.removeEventListener("focus", h);
  }, [phase, checkWatched, refresh, showToast]);

  // `idle`: bloqueo por inactividad. `manual`: botón Bloquear, menú de la bandeja o al ocultar la ventana.
  const lock = useCallback(async (kind: "idle" | "manual" = "idle") => {
    // Por inactividad, Rust pasa la ventana a la bandeja antes de bloquear (ver `lock_idle`).
    await (kind === "idle" ? api.lockIdle() : api.lock());
    setHello(await api.helloStatus().catch(() => ({ supported: false, enabled: false })));
    setHelloMode(kind === "idle" ? "interaction" : "return");
    setVaults([]);
    setQuery("");
    setTagFilter(null);
    setCursor(0);
    setDialog(null);
    setOpening(null);
    setRestore(null);
    setBrowse(null); // Rust ya ha cerrado el vault; aquí se descarta lo que la interfaz tenía
    setToasts([]);
    setLog([]);
    setIsNew(false);
    setPhase("locked");
  }, []);

  // Bloqueo automático por inactividad.
  useEffect(() => {
    if (phase !== "ready") return;
    let tm = window.setTimeout(lock, AUTO_LOCK_MS);
    const reset = () => {
      window.clearTimeout(tm);
      tm = window.setTimeout(lock, AUTO_LOCK_MS);
    };
    const events = ["mousemove", "keydown", "mousedown"] as const;
    events.forEach((e) => window.addEventListener(e, reset));
    return () => {
      window.clearTimeout(tm);
      events.forEach((e) => window.removeEventListener(e, reset));
    };
  }, [phase, lock]);
  const countdown = useCountdown(AUTO_LOCK_MS, phase === "ready");

  // Atajos de la pantalla principal: Ctrl+F buscar, Ctrl+N añadir, Ctrl+, ajustes, Ctrl+L bloquear.
  useEffect(() => {
    const h = (e: KeyboardEvent) => {
      if (!(e.ctrlKey || e.metaKey) || e.altKey) return;
      const k = e.key.toLowerCase();
      if (k === "f") {
        e.preventDefault();
        searchRef.current?.focus();
        return;
      }
      if (phase !== "ready" || browse || dialog) return;
      if (k === "n") {
        e.preventDefault();
        setDialog({ kind: "form", vault: null });
      } else if (k === ",") {
        e.preventDefault();
        setDialog({ kind: "settings" });
      } else if (k === "l") {
        e.preventDefault();
        lock("manual");
      }
    };
    window.addEventListener("keydown", h);
    return () => window.removeEventListener("keydown", h);
  }, [phase, browse, dialog, lock]);

  // Preferencias (orden, atajo…): se recargan al desbloquear y al cerrar un diálogo (p. ej. Ajustes).
  useEffect(() => {
    if (phase === "ready" && !dialog) api.getPrefs().then(applyPrefs).catch(() => {});
  }, [phase, dialog, applyPrefs]);

  // El foco vive en el buscador siempre que se ve la pantalla principal sin diálogos.
  useEffect(() => {
    if (phase === "ready" && !dialog) searchRef.current?.focus();
  }, [phase, dialog]);

  useEffect(() => {
    if (phase !== "ready") return;
    const focusSearch = () => !dialog && searchRef.current?.focus();
    window.addEventListener("focus", focusSearch);
    // El atajo global, la bandeja y una segunda ejecución piden enfocar el buscador desde Rust.
    const unlisten = listen("focus-search", focusSearch);
    return () => {
      window.removeEventListener("focus", focusSearch);
      unlisten.then((f) => f());
    };
  }, [phase, dialog]);

  // Rust cierra el vault abierto tras un rato sin actividad.
  useEffect(() => {
    const unlisten = listen("vault-closed", () => {
      setBrowse(null);
      showToast(translate("vault.closedIdle"));
    });
    return () => {
      unlisten.then((f) => f());
    };
  }, [showToast]);

  // «Bloquear» desde el menú de la bandeja (Rust ya ha bloqueado el almacén).
  useEffect(() => {
    const unlisten = listen("lock-request", () => lock("manual"));
    return () => {
      unlisten.then((f) => f());
    };
  }, [lock]);

  const sorted = useMemo(
    () =>
      [...vaults].sort(
        (a, b) =>
          Number(b.favorite) - Number(a.favorite) ||
          (prefs.sortByName ? 0 : (b.lastOpened ?? 0) - (a.lastOpened ?? 0)) ||
          a.client.localeCompare(b.client, undefined, { sensitivity: "base" }),
      ),
    [vaults, prefs.sortByName],
  );

  // Todas las etiquetas en uso, de la más usada a la menos (a igualdad, por orden alfabético).
  const tagCounts = useMemo(() => {
    const m = new Map<string, { label: string; n: number }>();
    for (const v of vaults) for (const tag of v.tags) {
      const k = tag.toLowerCase();
      m.set(k, { label: m.get(k)?.label ?? tag, n: (m.get(k)?.n ?? 0) + 1 });
    }
    return [...m.values()].sort((a, b) => b.n - a.n || a.label.localeCompare(b.label, undefined, { sensitivity: "base" }));
  }, [vaults]);
  const allTags = useMemo(() => tagCounts.map((x) => x.label), [tagCounts]);

  // Si la etiqueta activa deja de existir (al editar o borrar clientes), se quita el filtro en vez de dejar la lista vacía.
  useEffect(() => {
    if (tagFilter && !allTags.some((x) => x.toLowerCase() === tagFilter.toLowerCase())) setTagFilter(null);
  }, [allTags, tagFilter]);

  const filtered = useMemo(() => {
    const q = norm(deferred.trim());
    const byTag = tagFilter ? sorted.filter((v) => v.tags.some((x) => x.toLowerCase() === tagFilter.toLowerCase())) : sorted;
    if (!q) return byTag;
    return byTag.filter((v) => norm(v.client).includes(q) || norm(v.path).includes(q) || v.tags.some((x) => norm(x).includes(q)));
  }, [sorted, deferred, tagFilter]);

  // La selección vuelve a la primera coincidencia al cambiar la búsqueda y nunca sale de la lista.
  useEffect(() => setCursor(0), [deferred, tagFilter]);
  const cursorIdx = Math.max(0, Math.min(cursor, filtered.length - 1));

  async function open(v: Vault) {
    setOpening({ id: v.id, phase: "opening" });
    addLog("info", translate("c.logOpening", { name: v.client }));
    try {
      await Promise.all([api.openVault(v.id), sleep(MIN_OPENING_MS)]);
      setOpening({ id: v.id, phase: "done" });
      addLog("ok", translate("c.logOpenedKp", { name: v.client }));
      await sleep(DONE_MS);
    } catch (e) {
      showToast(errMsg(e), "error");
    } finally {
      setOpening(null);
      refresh(); // el orden por último uso cambia tras abrir
    }
  }

  // Enter: navegar el vault dentro de la app. Si el cliente pide abrirse siempre en KeePassXC, o no tiene
  // contraseña ni keyfile guardadas (no se puede descifrar sin preguntar), se abre en KeePassXC como siempre.
  async function browseVault(v: Vault) {
    if (v.openExternal || (!v.hasPassword && !v.keyfile)) return open(v);
    setOpening({ id: v.id, phase: "opening" });
    addLog("info", translate("c.logOpening", { name: v.client }));
    try {
      const [tree] = await Promise.all([api.openTree(v.id), sleep(600)]);
      addLog("ok", translate("c.logOpenedApp", { name: v.client }));
      setBrowse({ vault: v, tree });
    } catch (e) {
      showToast(errMsg(e), "error");
      // Si el fichero no abre y hay una copia de antes del último cambio, se ofrece recuperarla.
      const code = (e as { code?: string }).code;
      if ((code === "vaultCorrupt" || code === "vaultWrongKey") && (await api.hasBackup(v.id).catch(() => false))) setRestore(v);
    } finally {
      setOpening(null);
      refresh();
    }
  }

  const closeBrowser = useCallback(() => {
    setBrowse((b) => {
      if (b) addLog("info", translate("c.logClosed", { name: b.vault.client }));
      return null;
    });
    api.closeVault().catch(() => {});
  }, [addLog]);

  async function toggleFavorite(v: Vault) {
    const favorite = !v.favorite;
    setVaults((vs) => vs.map((x) => (x.id === v.id ? { ...x, favorite } : x)));
    try {
      await api.setFavorite(v.id, favorite);
    } catch (e) {
      setVaults((vs) => vs.map((x) => (x.id === v.id ? { ...x, favorite: v.favorite } : x)));
      showToast(errMsg(e), "error");
    }
  }

  function onSearchKey(e: React.KeyboardEvent<HTMLInputElement>) {
    if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      e.preventDefault();
      if (!filtered.length) return;
      const step = e.key === "ArrowDown" ? 1 : -1;
      setCursor((c) => Math.max(0, Math.min(filtered.length - 1, Math.min(c, filtered.length - 1) + step)));
    } else if (e.key === "Enter") {
      const v = filtered[cursorIdx];
      if (v && !opening) (e.shiftKey ? open(v) : browseVault(v));
    } else if (e.key === "Escape" && (query || tagFilter)) {
      setQuery("");
      setTagFilter(null);
    }
  }

  // Tras borrar todos los datos la app queda como en el primer arranque: crear contraseña maestra.
  const resetDone = useCallback(() => {
    setBrowse(null);
    setVaults([]);
    setQuery("");
    setDialog(null);
    setOpening(null);
    setLog([]);
    setHello((h) => ({ ...h, enabled: false }));
    setHelloMode("return");
    setIsNew(true);
    setPhase("locked");
  }, []);

  // Tras importar, la lista y las preferencias (tema, idioma…) pueden haber cambiado por completo.
  const importedDone = useCallback(async () => {
    await refresh();
    applyPrefs(await api.getPrefs());
  }, [refresh, applyPrefs]);

  const saved = async (msg: string) => {
    setDialog(null);
    await refresh();
    showToast(msg);
  };

  if (phase === "loading") return <Shell path="~/">{null}</Shell>;
  if (phase === "locked") {
    return (
      <Shell path={isNew ? "~/init" : "~/lock"}>
        <UnlockScreen
          key={helloMode + hello.enabled + isNew}
          isNew={isNew}
          hello={hello.enabled}
          helloMode={helloMode}
          version={appVersion}
          onLocation={async () => {
            const s = await api.status();
            setIsNew(!s.exists);
            setHello(await api.helloStatus().catch(() => ({ supported: false, enabled: false })));
          }}
          onUnlocked={async () => {
            await enter();
            setIsNew(false);
            setPhase("ready");
          }}
        />
      </Shell>
    );
  }

  const q = query.trim();
  const filtering = !!q || !!tagFilter;
  const countText = filtering
    ? t("c.countOf", { n: pad2(filtered.length), total: pad2(vaults.length) })
    : t(vaults.length === 1 ? "c.countClient" : "c.countClients", { n: pad2(vaults.length) });

  const statusLine = (screen: string) => (
    <StatusLine screen={screen}>
      <span className="sg">⏱ {countdown}</span>
      {kpConfigured !== null && <span className={`sg ${kpConfigured ? "ok glow" : ""}`}>{kpConfigured ? "keepassxc ✓" : "keepassxc auto"}</span>}
      <span className="sg b"><span className="d" style={{ color: "var(--kp-ok)" }} />{t("c.session")}</span>
    </StatusLine>
  );

  if (browse) {
    return (
      <Shell path={`~/vault/${browse.vault.client}`}>
        <VaultBrowser
          vault={browse.vault}
          tree={browse.tree}
          prefs={prefs}
          onBack={closeBrowser}
          onOpenKeepass={() => {
            const v = browse.vault;
            closeBrowser();
            open(v);
          }}
          notify={showToast}
          onTree={(tree) => setBrowse((b) => b && { ...b, tree })}
        />
        {statusLine("vault")}
        <Toasts items={toasts} onClose={closeToast} />
      </Shell>
    );
  }

  return (
    <Shell path="~/vaults">
      <label className="pn srch">
        <span className="lg">{t("c.search")}</span>
        <span className="ps glow" aria-hidden="true">kp&gt;</span>
        <span className="ps2" aria-hidden="true">find</span>
        <span className="sr">{t("search.placeholder")}</span>
        <input
          ref={searchRef}
          type="search"
          autoFocus
          placeholder={t("c.searchPh")}
          value={query}
          disabled={vaults.length === 0}
          onChange={(e) => setQuery(e.target.value)}
          onKeyDown={onSearchKey}
        />
        {query ? (
          <button className="tb" onClick={() => setQuery("")} aria-label={t("search.clear")}><IconX /></button>
        ) : (
          <span className="kb">CTRL F</span>
        )}
      </label>

      <div className="pn lst">
        <span className="lg">{t("c.vaults")}</span>
        <span className="lg r"><b>{countText}</b></span>
        {tagCounts.length > 0 && (
          <div className="tagbar" role="group" aria-label={t("list.tagFilter")}>
            <button className={`tagchip ${tagFilter ? "" : "on"}`} aria-pressed={!tagFilter} onClick={() => setTagFilter(null)}>
              {t("list.tagAll")}
            </button>
            {tagCounts.map((x) => {
              const on = tagFilter?.toLowerCase() === x.label.toLowerCase();
              return (
                <button key={x.label} className={`tagchip ${on ? "on" : ""}`} aria-pressed={on} onClick={() => setTagFilter(on ? null : x.label)}>
                  {x.label} <span className="n">{x.n}</span>
                </button>
              );
            })}
          </div>
        )}
        <VaultList
          vaults={filtered}
          total={vaults.length}
          query={query}
          tag={tagFilter}
          opening={opening}
          cursor={cursorIdx}
          onCursor={setCursor}
          onToggleFavorite={toggleFavorite}
          onOpen={browseVault}
          onOpenKeepass={open}
          onEdit={(v) => setDialog({ kind: "form", vault: v })}
          onAdd={() => setDialog({ kind: "form", vault: null })}
          onScan={() => setDialog({ kind: "scan" })}
          onClear={() => {
            setQuery("");
            setTagFilter(null);
            searchRef.current?.focus();
          }}
        />
      </div>

      <LogPanel lines={log} />

      <div className="keys">
        <Key k="N" label={t("c.keyAdd")} shortcut="Ctrl+N" pri onClick={() => setDialog({ kind: "form", vault: null })} />
        <Key k="S" label={t("c.keyFolders")} onClick={() => setDialog({ kind: "watch" })} />
        <Key k="," label={t("c.keySettings")} shortcut="Ctrl+," onClick={() => setDialog({ kind: "settings" })} />
        <Key k="L" label={t("c.keyLock")} shortcut="Ctrl+L" onClick={() => lock("manual")} />
      </div>
      {statusLine("vaults")}

      {dialog?.kind === "form" && (
        <VaultForm vault={dialog.vault} onClose={() => setDialog(null)} onSaved={saved} allTags={allTags} onFromTemplate={() => setDialog({ kind: "template" })} />
      )}
      {dialog?.kind === "template" && (
        <TemplateDialog
          onClose={() => setDialog(null)}
          onCreated={async (vault) => {
            await refresh();
            showToast(translate("template.created", { name: vault.client }));
            // La copia tiene la contraseña de la plantilla: se abre su ficha para guardarla.
            setDialog({ kind: "form", vault });
          }}
        />
      )}
      {dialog?.kind === "scan" && (
        <ScanDialog
          rescan={dialog.rescan}
          onClose={() => setDialog(null)}
          onImported={async () => {
            await saved(t("toast.imported"));
          }}
        />
      )}
      {dialog?.kind === "watch" && (
        <WatchDialog
          onClose={() => setDialog(null)}
          onAdd={() => setDialog({ kind: "scan" })}
          onRescan={(path) => setDialog({ kind: "scan", rescan: path })}
          onCheck={() => {
            setDialog(null);
            checkWatched(false);
          }}
        />
      )}
      {dialog?.kind === "update" && (
        <UpdateDialog
          release={dialog.release}
          current={appVersion}
          onLater={() => {
            snoozedRef.current = dialog.release.version;
            setDialog(null);
          }}
          onIgnore={async () => {
            const v = dialog.release.version;
            setDialog(null);
            try {
              applyPrefs(await api.ignoreUpdate(v));
              showToast(t("update.ignored", { v }));
            } catch (e) {
              showToast(errMsg(e), "error");
            }
          }}
        />
      )}
      {dialog?.kind === "sync" && <SyncDialog report={dialog.report} onClose={() => setDialog(null)} onDone={saved} />}
      {dialog?.kind === "settings" && (
        <SettingsDialog
          onClose={() => {
            setDialog(null);
            api.getSettings().then((s) => setKpConfigured(!!s.keepassxcPath)).catch(() => {});
          }}
          onPrefs={applyPrefs}
          onReset={resetDone}
          onImported={importedDone}
        />
      )}

      {restore && (
        <Modal
          title={t("restore.title")}
          onClose={() => setRestore(null)}
          footer={
            <>
              <span className="grow" />
              <button className="btn btn-ghost" autoFocus onClick={() => setRestore(null)}>{t("common.cancel")}</button>
              <button
                className="btn btn-primary"
                onClick={() => {
                  const v = restore;
                  setRestore(null);
                  api.restoreBackup(v.id).then(() => showToast(translate("restore.done"))).catch((e) => showToast(errMsg(e), "error"));
                }}
              >
                {t("restore.go")}
              </button>
            </>
          }
        >
          <Alert kind="warn">{t("restore.text", { name: restore.client })}</Alert>
        </Modal>
      )}
      <Toasts items={toasts} onClose={closeToast} />
    </Shell>
  );
}
