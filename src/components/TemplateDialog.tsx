import { FormEvent, useState } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import { api, errMsg, Vault } from "../api";
import { useT } from "../i18n";
import { Modal } from "./Modal";
import { Alert, Note } from "./ui";

interface Props {
  onClose: () => void;
  onCreated: (vault: Vault) => void;
}

/** Crea un vault copiando la plantilla de Ajustes: solo hacen falta el nombre y la carpeta. */
export function TemplateDialog({ onClose, onCreated }: Props) {
  const t = useT();
  const [name, setName] = useState("");
  const [folder, setFolder] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");

  async function browse() {
    const sel = await open({ directory: true, multiple: false });
    if (typeof sel === "string") setFolder(sel);
  }

  async function submit(e: FormEvent) {
    e.preventDefault();
    if (busy || !name.trim() || !folder.trim()) return;
    setBusy(true);
    setError("");
    try {
      onCreated(await api.createFromTemplate(name, folder.trim()));
    } catch (err) {
      setError(errMsg(err));
      setBusy(false);
    }
  }

  return (
    <Modal
      title={t("template.title")}
      command="vault new"
      onClose={onClose}
      footer={
        <>
          <span className="grow" />
          <button type="button" className="btn btn-ghost" onClick={onClose}>{t("common.cancel")}</button>
          <button type="submit" form="template-form" className="btn btn-primary" disabled={busy || !name.trim() || !folder.trim()}>
            {t("edit.create")}
          </button>
        </>
      }
    >
      <form id="template-form" onSubmit={submit} style={{ display: "contents" }}>
        <div className="field">
          <label className="label" htmlFor="t-name">{t("template.name")}</label>
          <div className="input"><input id="t-name" className="input-el" autoFocus autoComplete="off" value={name} onChange={(e) => setName(e.target.value)} /></div>
        </div>
        <div className="field">
          <label className="label" htmlFor="t-folder">{t("template.folder")}</label>
          <div className="input-row">
            <div className="input"><input id="t-folder" className="input-el mono" value={folder} onChange={(e) => setFolder(e.target.value)} /></div>
            <button type="button" className="btn btn-secondary" onClick={browse}>{t("common.browse")}</button>
          </div>
        </div>
      </form>
      <Note>{t("template.note")}</Note>
      {error && <Alert kind="err">{error}</Alert>}
    </Modal>
  );
}
