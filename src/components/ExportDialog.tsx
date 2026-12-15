import { useState } from "react";
import { api, errMsg, Prefs, Vault } from "../api";
import { useT } from "../i18n";
import { Modal } from "./Modal";
import { IconCopy, IconDice, IconEye, IconEyeOff } from "./Icons";
import { Alert } from "./ui";
import { estimateEntropy, generatePassphrase, Strength, strengthOf } from "../passphrase";

export type ExportTarget = { kind: "group"; groupId: string; name: string } | { kind: "entry"; entryId: string; name: string };

interface Props {
  vault: Vault;
  target: ExportTarget;
  prefs: Prefs;
  /** Ruta dentro del vault, para el subtítulo (como en el informe para compartir). */
  where?: string;
  onClose: () => void;
  notify: (msg: string, kind?: "ok" | "error") => void;
}

/** Palabras por sugerencia: varias longitudes, de más memorable a más fuerte. */
const SUGGEST_WORDS = [4, 5, 6];

/**
 * Exporta una carpeta (con todo su contenido) o una entrada suelta a un `.kdbx` nuevo, protegido con
 * una contraseña propia elegida aquí. El fichero y la contraseña los genera y los pide Rust; esto solo
 * recoge la contraseña (con sugerencias memorables) y el destino. Tras exportar, el diálogo sigue
 * abierto con la contraseña a la vista para poder copiarla: una vez cerrado no hay otra forma de verla.
 */
export function ExportDialog({ vault, target, prefs, where, onClose, notify }: Props) {
  const t = useT();
  const [password, setPassword] = useState("");
  const [visible, setVisible] = useState(false);
  const [suggestions, setSuggestions] = useState<string[] | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [done, setDone] = useState(false);

  const strength: Strength | null = password ? strengthOf(estimateEntropy(password)) : null;
  const strengthCls = strength === "weak" ? "err" : strength === "fair" ? "warn" : strength ? "ok" : "";

  const suggest = () => setSuggestions(SUGGEST_WORDS.map((n) => generatePassphrase(n)));
  const useSuggestion = (s: string) => {
    setPassword(s);
    setVisible(true);
  };

  const copyPassword = () =>
    api
      .copyText(password)
      .then(() => notify(prefs.clipboardClearSecs > 0 ? t("vault.copiedClear", { s: prefs.clipboardClearSecs }) : t("vault.copied")))
      .catch((e) => notify(errMsg(e), "error"));

  async function go() {
    setBusy(true);
    setError("");
    try {
      const saved =
        target.kind === "group"
          ? await api.exportGroup(vault.id, target.groupId, vault.client, target.name, password)
          : await api.exportEntry(vault.id, target.entryId, vault.client, target.name, password);
      if (saved) {
        setVisible(true);
        setDone(true);
      } else {
        setBusy(false);
      }
    } catch (e) {
      setError(errMsg(e));
      setBusy(false);
    }
  }

  const footer = done ? (
    <>
      <span className="grow" />
      <button className="btn btn-primary" onClick={onClose} autoFocus>{t("common.close")}</button>
    </>
  ) : (
    <>
      <span className="grow" />
      <button className="btn btn-ghost" onClick={onClose} disabled={busy}>{t("common.cancel")}</button>
      <button className="btn btn-primary" onClick={go} disabled={busy || !password}>
        {busy ? t("export.exporting") : t("export.go")}
      </button>
    </>
  );

  return (
    <Modal
      title={t(target.kind === "group" ? "export.titleGroup" : "export.titleEntry")}
      command={target.kind === "group" ? "vault export-group" : "vault export-entry"}
      subtitle={[vault.client, where].filter(Boolean).join(" › ") || target.name}
      onClose={onClose}
      footer={footer}
    >
      {done ? (
        <Alert kind="ok">{t("export.done", { name: target.name || t("vault.untitled") })}</Alert>
      ) : (
        <Alert kind="warn">{t("export.warn")}</Alert>
      )}

      <div className="field">
        <label className="label" htmlFor="exp-pw">{t("export.password")}</label>
        <div className="input">
          <input
            id="exp-pw"
            className="input-el mono"
            type={visible ? "text" : "password"}
            autoComplete="off"
            autoFocus={!done}
            readOnly={done}
            value={password}
            placeholder={t("export.passwordPh")}
            onChange={(e) => setPassword(e.target.value)}
          />
          <button
            type="button"
            className="btn btn-icon plain"
            onClick={() => setVisible((v) => !v)}
            aria-label={t(visible ? "vault.hide" : "vault.show")}
            title={t(visible ? "vault.hide" : "vault.show")}
          >
            {visible ? <IconEyeOff className="s16" /> : <IconEye className="s16" />}
          </button>
          <button type="button" className="btn btn-icon plain" onClick={copyPassword} disabled={!password} aria-label={t("vault.copy")} title={t("vault.copy")}>
            <IconCopy className="s16" />
          </button>
        </div>
        {!done && strength && <span className={`help ${strengthCls}`}>{t(`export.strength.${strength}`)}</span>}
      </div>

      {!done && (
        <div className="field">
          <button type="button" className="btn btn-secondary" onClick={suggest}>
            <IconDice className="s16" /> {t("export.suggest")}
          </button>
          {suggestions && (
            <div className="results">
              <div className="results-list">
                {suggestions.map((s) => (
                  <button key={s} type="button" className="res res-btn" onClick={() => useSuggestion(s)}>
                    <span className="res-txt">
                      <span className="res-name mono">{s}</span>
                    </span>
                  </button>
                ))}
              </div>
            </div>
          )}
        </div>
      )}

      {error && <Alert kind="err">{error}</Alert>}
    </Modal>
  );
}
