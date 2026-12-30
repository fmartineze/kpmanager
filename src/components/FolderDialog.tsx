import { useState } from "react";
import { api, errMsg, VaultTree } from "../api";
import { useT } from "../i18n";
import { Modal } from "./Modal";
import { Alert, Note } from "./ui";

interface Props {
  vaultId: string;
  parentId: string;
  where: string;
  upgrade: boolean;
  onSaved: (tree: VaultTree) => void;
  onClose: () => void;
  notify: (msg: string, kind?: "ok" | "error") => void;
}

export function FolderDialog({ vaultId, parentId, where, upgrade, onSaved, onClose, notify }: Props) {
  const t = useT();
  const [name, setName] = useState("");
  const [busy, setBusy] = useState(false);
  const [locked, setLocked] = useState(false); // KeePassXC lo tiene abierto: hay que confirmar
  const [error, setError] = useState("");

  async function go() {
    if (busy || !name.trim()) return;
    setBusy(true);
    setError("");
    try {
      const saved = await api.addGroup(vaultId, parentId, name, locked);
      notify(t("edit.saved"));
      onSaved(saved.tree);
      onClose();
    } catch (e) {
      if ((e as { code?: string }).code === "editLocked") setLocked(true);
      else setError(errMsg(e));
      setBusy(false);
    }
  }

  return (
    <Modal
      title={t("edit.newFolder")}
      command="vault mkdir"
      subtitle={where}
      onClose={onClose}
      footer={
        <>
          <span className="grow" />
          <button className="btn btn-ghost" onClick={onClose} disabled={busy}>{t("common.cancel")}</button>
          <button className="btn btn-primary" onClick={go} disabled={busy || !name.trim()}>
            {busy ? t("edit.saving") : t(locked ? "edit.saveAnyway" : "edit.create")}
          </button>
        </>
      }
    >
      <div className="field">
        <label className="label" htmlFor="folder-name">{t("edit.folderName")}</label>
        <div className="input">
          <input id="folder-name" className="input-el" autoFocus autoComplete="off" value={name} onChange={(e) => setName(e.target.value)} onKeyDown={(e) => e.key === "Enter" && (e.preventDefault(), go())} />
        </div>
      </div>
      {upgrade && <Note>{t("edit.upgradeNote")}</Note>}
      {locked && <Alert kind="warn">{t("edit.lockedText")}</Alert>}
      {error && <Alert kind="err">{error}</Alert>}
    </Modal>
  );
}
