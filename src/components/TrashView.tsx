import { useCallback, useEffect, useState } from "react";
import { api, entryName, EntryRow, EntryVersion, errMsg, GroupNode, Prefs, VaultTree } from "../api";
import { useT } from "../i18n";
import { DeleteDialog, Doomed } from "./DeleteDialog";
import { EntryData, Focused } from "./EntryData";
import { Toolbar } from "./Toolbar";
import { useListKeys } from "./useListKeys";
import { IconBack, IconFolder, IconKey, IconRestore, IconTrash } from "./Icons";
import { Modal } from "./Modal";
import { Alert, Note } from "./ui";

interface Props {
  vaultId: string;
  client: string;
  prefs: Prefs;
  /** En un vault de solo lectura se puede consultar, pero no restaurar ni eliminar. */
  canEdit: boolean;
  upgrade: boolean;
  /** El árbol del vault cambió (algo se restauró o se eliminó). */
  onChanged: (tree: VaultTree) => void;
  onClose: () => void;
  notify: (msg: string, kind?: "ok" | "error") => void;
}

/** La papelera del vault: consultar lo eliminado, restaurarlo o eliminarlo del todo. */
export function TrashView({ vaultId, client, prefs, canEdit, upgrade, onChanged, onClose, notify }: Props) {
  const t = useT();
  const [bin, setBin] = useState<VaultTree | null>(null);
  const [path, setPath] = useState<string[]>([]); // carpetas eliminadas por las que se ha entrado
  const [sel, setSel] = useState<{ row: EntryRow; data: EntryVersion } | null>(null);
  const [doomed, setDoomed] = useState<Doomed | null>(null);
  const [locked, setLocked] = useState<string | null>(null); // restauración pendiente de «aun así»
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [focused, setFocused] = useState<Focused | null>(null);

  const load = useCallback(() => api.trashTree(vaultId).then(setBin).catch((e) => setError(errMsg(e))), [vaultId]);
  useEffect(() => {
    load();
  }, [load]);

  const here = path[path.length - 1] ?? bin?.root;
  const folders = bin?.groups.filter((g) => g.parent === here) ?? [];
  const entries = bin?.entries.filter((e) => e.group === here) ?? [];
  const crumbs = path.map((id) => bin?.groups.find((g) => g.id === id)?.name ?? "");
  const where = [client, t("trash.title"), ...crumbs].join(" › ");
  const nameOf = (item: EntryRow | GroupNode) => ("group" in item ? entryName(item) : item.name) || t("vault.untitled");

  const back = () => {
    if (sel) {
      setFocused(null);
      setSel(null);
    } else if (path.length) setPath(path.slice(0, -1));
    else onClose();
  };

  useEffect(() => {
    const h = (e: KeyboardEvent) => {
      if (doomed || locked || e.defaultPrevented || (e.key !== "Escape" && e.key !== "Backspace")) return;
      e.preventDefault();
      back();
    };
    window.addEventListener("keydown", h);
    return () => window.removeEventListener("keydown", h);
  });

  const changed = (tree: VaultTree) => {
    onChanged(tree);
    setSel(null);
    load();
  };

  async function restore(item: string, force = false) {
    if (busy) return;
    setBusy(true);
    setLocked(null);
    setError("");
    try {
      const saved = await api.restoreItem(vaultId, item, force);
      notify(t("trash.restored"));
      changed(saved.tree);
    } catch (e) {
      if ((e as { code?: string }).code === "editLocked") setLocked(item);
      else setError(errMsg(e));
    }
    setBusy(false);
  }

  const purge = (item: EntryRow | GroupNode) =>
    setDoomed({
      title: t("trash.purgeTitle"),
      where,
      text: t("trash.purgeText", { name: nameOf(item) }),
      done: t("delete.done"),
      run: (identity, force) => api.purgeTrash(vaultId, item.id, identity, force),
      onDone: () => {},
    });

  const empty = () =>
    setDoomed({
      title: t("trash.emptyTitle"),
      where: client,
      text: t("trash.emptyText"),
      done: t("trash.emptied"),
      run: (identity, force) => api.purgeTrash(vaultId, null, identity, force),
      onDone: () => setPath([]),
    });

  const open = (row: EntryRow) =>
    api.trashEntry(vaultId, row.id).then((data) => setSel({ row, data })).catch((e) => notify(errMsg(e), "error"));

  const list: (EntryRow | GroupNode)[] = [...folders, ...entries];
  const enter = (item: EntryRow | GroupNode) => ("group" in item ? open(item) : setPath([...path, item.id]));
  const idle = !doomed && !locked;
  const [cur, setCur] = useListKeys(idle && !sel, list.length, (key, i) => {
    const item = list[i];
    if (!item) return false;
    if (key === "Enter") enter(item);
    else if (canEdit && key.toLowerCase() === "r") restore(item.id);
    else if (canEdit && key === "Delete") purge(item);
    else return false;
    return true;
  });
  // Al entrar o salir de una carpeta eliminada se empieza por arriba.
  useEffect(() => setCur(0), [here, setCur]);

  useEffect(() => {
    if (!sel || !idle || !canEdit) return;
    const h = (e: KeyboardEvent) => {
      if (e.defaultPrevented || e.ctrlKey || e.altKey || e.metaKey) return;
      if (e.key.toLowerCase() === "r") restore(sel.row.id);
      else if (e.key === "Delete") purge(sel.row);
      else return;
      e.preventDefault();
    };
    window.addEventListener("keydown", h);
    return () => window.removeEventListener("keydown", h);
  });

  useEffect(() => {
    if (!idle || sel || path.length || !canEdit || !list.length) return;
    const h = (e: KeyboardEvent) => {
      if (e.key !== "Delete" || !e.shiftKey) return;
      e.preventDefault();
      e.stopImmediatePropagation();
      empty();
    };
    // En captura: antes de que Supr actúe sobre el elemento resaltado.
    window.addEventListener("keydown", h, true);
    return () => window.removeEventListener("keydown", h, true);
  });

  const line = (item: EntryRow | GroupNode, i: number) => (
    <div className={`trash-row ${i === cur ? "is-focus" : ""}`} data-nav={i} key={item.id}>
      <button type="button" className="trash-main" onClick={() => enter(item)}>
        {"group" in item ? <IconKey className="s16" /> : <IconFolder className="s16" />}
        <span>
          <strong>{nameOf(item)}</strong>
          {"group" in item && item.username && <small>{item.username}</small>}
        </span>
      </button>
      {canEdit && (
        <>
          <button className="btn btn-icon plain" onClick={() => restore(item.id)} disabled={busy} aria-label={t("history.restore")} title={t("history.restore")}>
            <IconRestore className="s16" />
          </button>
          <button className="btn btn-icon plain danger" onClick={() => purge(item)} disabled={busy} aria-label={t("trash.purgeTitle")} title={t("trash.purgeTitle")}>
            <IconTrash className="s16" />
          </button>
        </>
      )}
    </div>
  );

  return (
    <>
      <div className="head">
        <div className="vb-top">
          <button className="btn btn-icon" onClick={back} aria-label={t("vault.back")} autoFocus>
            <IconBack /><span className="tip">{t("vault.back")}</span>
          </button>
          <div className="vb-title">
            <span className="vb-name">{sel ? nameOf(sel.row) : t("trash.title")}</span>
            <span className="crumbs"><span className="crumb on">{where}</span></span>
          </div>
        </div>
      </div>

      <div className="detail form">
        {error && <Alert kind="err">{error}</Alert>}
        {!bin && !error && <div className="detail-loading"><span className="spin big" /></div>}
        {bin && !sel && (
          <>
            {folders.length + entries.length === 0 && <div className="help">{t("trash.none")}</div>}
            {list.map(line)}
          </>
        )}
        {sel && (
          <EntryData
            key={sel.row.id}
            data={sel.data}
            active={idle}
            onFocus={setFocused}
            reveal={(field) => api.revealSecret(vaultId, sel.row.id, field)}
            copy={(field) =>
              api
                .copySecret(vaultId, sel.row.id, field)
                .then(() => notify(prefs.clipboardClearSecs > 0 ? t("vault.copiedClear", { s: prefs.clipboardClearSecs }) : t("vault.copied")))
                .catch((e) => notify(errMsg(e), "error"))
            }
            onError={(e) => notify(errMsg(e), "error")}
          />
        )}
      </div>

      <Toolbar
        items={[
          { k: "⌫", label: t("hint.back"), onClick: back },
          !sel && list.length > 0 && { k: "↵", label: t("tool.open"), onClick: () => enter(list[cur]) },
          !!sel && !!focused && { k: "C", label: t("hint.copy"), onClick: focused.copy },
          !!sel && !!focused?.secret && { k: "V", label: t(focused.shown ? "hint.hide" : "hint.reveal"), onClick: focused.toggle },
          canEdit && (!!sel || list.length > 0) && { k: "R", label: t("history.restore"), onClick: () => restore(sel ? sel.row.id : list[cur].id), disabled: busy, pri: true },
          canEdit && (!!sel || list.length > 0) && { k: t("delete.key"), label: t("delete.go"), onClick: () => purge(sel ? sel.row : list[cur]), disabled: busy, danger: true, title: t("trash.purgeTitle") },
          canEdit && !sel && !path.length && list.length > 0 && { k: `⇧${t("delete.key")}`, label: t("tool.emptyBin"), onClick: empty, disabled: busy, danger: true, title: t("trash.emptyTitle") },
        ]}
      />

      {doomed && <DeleteDialog target={doomed} upgrade={upgrade} notify={notify} onClose={() => setDoomed(null)} onDeleted={changed} />}
      {locked && (
        <Modal
          title={t("edit.lockedTitle")}
          onClose={() => setLocked(null)}
          footer={
            <>
              <span className="grow" />
              <button className="btn btn-ghost" autoFocus onClick={() => setLocked(null)}>{t("common.cancel")}</button>
              <button className="btn btn-primary" onClick={() => restore(locked, true)}>{t("edit.saveAnyway")}</button>
            </>
          }
        >
          <Alert kind="warn">{t("edit.lockedText")}</Alert>
          {upgrade && <Note>{t("edit.upgradeNote")}</Note>}
        </Modal>
      )}
    </>
  );
}
