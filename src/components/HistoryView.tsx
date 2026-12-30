import { useEffect, useState } from "react";
import { api, entryName, EntryRow, EntryVersion, errMsg, Prefs, VaultTree } from "../api";
import { getLang, useT } from "../i18n";
import { EntryData, Focused, useFieldName } from "./EntryData";
import { Toolbar } from "./Toolbar";
import { useListKeys } from "./useListKeys";
import { IconBack } from "./Icons";
import { Modal } from "./Modal";
import { Alert, Note } from "./ui";

interface Props {
  vaultId: string;
  row: EntryRow;
  where: string;
  prefs: Prefs;
  /** Sin edición (vault de solo lectura) se pueden ver las versiones, no restaurarlas. */
  canRestore: boolean;
  upgrade: boolean;
  onRestored: (tree: VaultTree) => void;
  onClose: () => void;
  notify: (msg: string, kind?: "ok" | "error") => void;
}

/** Versiones anteriores de una entrada: verlas, copiar sus datos y volver a una de ellas. */
export function HistoryView({ vaultId, row, where, prefs, canRestore, upgrade, onRestored, onClose, notify }: Props) {
  const t = useT();
  const [versions, setVersions] = useState<EntryVersion[] | null>(null);
  const [sel, setSel] = useState<EntryVersion | null>(null);
  const fieldName = useFieldName();
  const [focused, setFocused] = useState<Focused | null>(null);
  const [ask, setAsk] = useState<"restore" | "locked" | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");

  useEffect(() => {
    let alive = true;
    api.entryHistory(vaultId, row.id).then((x) => alive && setVersions(x)).catch((e) => alive && setError(errMsg(e)));
    return () => {
      alive = false;
    };
  }, [vaultId, row.id]);

  const back = () => {
    if (!sel) return onClose();
    setError("");
    setFocused(null);
    setSel(null);
  };

  useEffect(() => {
    const h = (e: KeyboardEvent) => {
      if (ask || e.defaultPrevented || (e.key !== "Escape" && e.key !== "Backspace")) return;
      e.preventDefault();
      back();
    };
    window.addEventListener("keydown", h);
    return () => window.removeEventListener("keydown", h);
  });

  const [cur] = useListKeys(!sel && !ask, versions?.length ?? 0, (key, i) => {
    if (key !== "Enter" || !versions?.[i]) return false;
    setSel(versions[i]);
    return true;
  });
  const canGoBack = !!sel && canRestore && sel.differs.some((d) => d !== "attachments");

  useEffect(() => {
    const h = (e: KeyboardEvent) => {
      if (ask || !canGoBack || e.defaultPrevented || e.ctrlKey || e.altKey || e.metaKey || e.key.toLowerCase() !== "r") return;
      e.preventDefault();
      setAsk("restore");
    };
    window.addEventListener("keydown", h);
    return () => window.removeEventListener("keydown", h);
  });

  const date = (seconds: number | null) =>
    seconds === null ? t("history.noDate") : new Date(seconds * 1000).toLocaleString(getLang(), { dateStyle: "medium", timeStyle: "short" });

  const copy = (field: string) => {
    if (!sel) return;
    api
      .copyVersionSecret(vaultId, row.id, sel.index, field)
      .then(() => notify(prefs.clipboardClearSecs > 0 ? t("vault.copiedClear", { s: prefs.clipboardClearSecs }) : t("vault.copied")))
      .catch((e) => notify(errMsg(e), "error"));
  };

  async function restore(force = false) {
    if (!sel || busy) return;
    setBusy(true);
    setAsk(null);
    setError("");
    try {
      const saved = await api.restoreVersion(vaultId, row.id, sel.index, force);
      notify(t("history.restored"));
      onRestored(saved.tree);
    } catch (e) {
      if ((e as { code?: string }).code === "editLocked") setAsk("locked");
      else setError(errMsg(e));
      setBusy(false);
    }
  }

  return (
    <>
      <div className="head">
        <div className="vb-top">
          <button className="btn btn-icon" onClick={back} aria-label={t("vault.back")} autoFocus>
            <IconBack /><span className="tip">{t("vault.back")}</span>
          </button>
          <div className="vb-title">
            <span className="vb-name">{sel ? date(sel.modified) : t("history.title")}</span>
            <span className="crumbs"><span className="crumb on">{[where, entryName(row) || t("vault.untitled")].filter(Boolean).join(" › ")}</span></span>
          </div>
          {canGoBack && (
            <button className="btn btn-primary btn-sm" onClick={() => setAsk("restore")} disabled={busy}>
              {busy ? t("edit.saving") : t("history.restore")}
            </button>
          )}
        </div>
      </div>

      <div className="detail form">
        {error && <Alert kind="err">{error}</Alert>}
        {!versions && !error && <div className="detail-loading"><span className="spin big" /></div>}
        {versions && !sel && (
          <>
            {versions.length === 0 && <div className="help">{t("history.none")}</div>}
            {versions.map((v, i) => (
              <button key={v.index} data-nav={i} type="button" className={`hist-item ${i === cur ? "is-focus" : ""}`} onClick={() => setSel(v)}>
                <strong>{date(v.modified)}</strong>
                <small>
                  {v.changed.length ? t("history.changed", { what: v.changed.map(fieldName).join(", ") }) : t("history.noChanges")}
                </small>
              </button>
            ))}
          </>
        )}
        {sel && (
          <>
            {sel.differs.length > 0 ? <Note>{t("history.diffNote")}</Note> : <Note>{t("history.same")}</Note>}
            <EntryData
              key={sel.index}
              data={sel}
              active={!ask}
              onFocus={setFocused}
              reveal={(field) => api.revealVersionSecret(vaultId, row.id, sel.index, field)}
              copy={copy}
              onError={(e) => notify(errMsg(e), "error")}
            />
          </>
        )}
      </div>

      <Toolbar
        items={[
          { k: "⌫", label: t("hint.back"), onClick: back },
          !sel && !!versions?.length && { k: "↵", label: t("tool.open"), onClick: () => setSel(versions[cur]) },
          !!sel && !!focused && { k: "C", label: t("hint.copy"), onClick: focused.copy },
          !!sel && !!focused?.secret && { k: "V", label: t(focused.shown ? "hint.hide" : "hint.reveal"), onClick: focused.toggle },
          canGoBack && { k: "R", label: t("history.restore"), onClick: () => setAsk("restore"), pri: true },
        ]}
      />

      {ask && sel && (
        <Modal
          title={t(ask === "restore" ? "history.restoreTitle" : "edit.lockedTitle")}
          onClose={() => setAsk(null)}
          footer={
            <>
              <span className="grow" />
              <button className="btn btn-ghost" autoFocus onClick={() => setAsk(null)}>{t("common.cancel")}</button>
              <button className="btn btn-primary" onClick={() => restore(ask === "locked")}>{t(ask === "restore" ? "history.restore" : "edit.saveAnyway")}</button>
            </>
          }
        >
          {ask === "restore" ? (
            <>
              <Alert kind="warn">{t("history.restoreText", { date: date(sel.modified) })}</Alert>
              {sel.differs.includes("attachments") && <Note>{t("history.attachmentsNote")}</Note>}
              {upgrade && <Note>{t("edit.upgradeNote")}</Note>}
            </>
          ) : (
            <Alert kind="warn">{t("edit.lockedText")}</Alert>
          )}
        </Modal>
      )}
    </>
  );
}
