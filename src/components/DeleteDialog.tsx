import { FormEvent, useEffect, useState } from "react";
import { api, errMsg, Identity, Saved, VaultTree } from "../api";
import { useT } from "../i18n";
import { IconFingerprint, IconTrash } from "./Icons";
import { Modal } from "./Modal";
import { Alert, Note } from "./ui";

/** Algo que se va a eliminar: qué decir y qué orden ejecutar una vez confirmada la identidad. */
export interface Doomed {
  title: string;
  where: string;
  text: string;
  done: string;
  run: (identity: Identity, force: boolean) => Promise<Saved>;
  onDone: () => void;
}

interface Props {
  target: Doomed;
  upgrade: boolean;
  onDeleted: (tree: VaultTree) => void;
  onClose: () => void;
  notify: (msg: string, kind?: "ok" | "error") => void;
}

/** Eliminar pide confirmar quién eres: contraseña maestra o Windows Hello. Lo comprueba Rust. */
export function DeleteDialog({ target, upgrade, onDeleted, onClose, notify }: Props) {
  const t = useT();
  const [password, setPassword] = useState("");
  const [hello, setHello] = useState(false);
  const [locked, setLocked] = useState(false); // KeePassXC lo tiene abierto: hay que aceptarlo
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");

  useEffect(() => {
    api.helloStatus().then((s) => setHello(s.enabled)).catch(() => {});
  }, []);

  async function go(identity: Identity) {
    if (busy) return;
    setBusy(true);
    setError("");
    try {
      const saved = await target.run(identity, locked);
      notify(target.done);
      onDeleted(saved.tree);
      target.onDone();
      onClose();
    } catch (e) {
      if ((e as { code?: string }).code === "editLocked") setLocked(true);
      else setError(errMsg(e));
      setBusy(false);
    }
  }

  const submit = (e: FormEvent) => {
    e.preventDefault();
    if (password) go({ kind: "password", password });
  };

  return (
    <Modal
      title={target.title}
      command="vault rm"
      subtitle={target.where}
      onClose={onClose}
      footer={
        <>
          <span className="grow" />
          <button type="button" className="btn btn-ghost" onClick={onClose} disabled={busy}>{t("common.cancel")}</button>
          <button type="submit" form="delete-form" className="btn btn-danger-solid" disabled={busy || !password}>
            <IconTrash className="s16" /> {t("delete.go")}
          </button>
        </>
      }
    >
      <Alert kind="warn">{target.text}</Alert>
      {locked && <Alert kind="warn">{t("delete.lockedText")}</Alert>}
      {upgrade && <Note>{t("edit.upgradeNote")}</Note>}
      <form id="delete-form" className="field" onSubmit={submit}>
        <label className="label" htmlFor="del-pw">{t("delete.password")}</label>
        <div className="input">
          <input id="del-pw" className="input-el" type="password" autoFocus autoComplete="off" value={password} onChange={(e) => setPassword(e.target.value)} disabled={busy} />
        </div>
      </form>
      {hello && (
        <button type="button" className="btn btn-secondary" onClick={() => go({ kind: "hello" })} disabled={busy}>
          <IconFingerprint className="s16" /> {t("delete.hello")}
        </button>
      )}
      {error && <Alert kind="err">{error}</Alert>}
    </Modal>
  );
}
