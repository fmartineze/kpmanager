import { useEffect, useMemo, useRef, useState } from "react";
import { api, EntryForm as EntryData, EntryInput, errMsg, ScannedOtp, TotpInput, VaultTree } from "../api";
import { useT } from "../i18n";
import { estimateEntropy, generatePassphrase, generatePassword, strengthOf } from "../passphrase";
import { IconBack, IconDice, IconEye, IconEyeOff, IconPlus, IconX } from "./Icons";
import { Modal } from "./Modal";
import { Alert, Check, Note } from "./ui";

interface Props {
  vaultId: string;
  /** `null` = entrada nueva en `groupId`. */
  entryId: string | null;
  groupId: string;
  /** «Cliente › carpeta», para la cabecera. */
  where: string;
  /** El primer guardado convertirá el fichero de KDBX 4.0 a 4.1. */
  upgrade: boolean;
  onSaved: (tree: VaultTree, entryId: string) => void;
  onCancel: () => void;
  notify: (msg: string, kind?: "ok" | "error") => void;
}

interface Custom {
  key: number;
  name: string;
  original: string | null;
  /** `null` = protegido que no se ha tocado. */
  value: string | null;
  protected: boolean;
}

interface Values {
  title: string;
  username: string;
  password: string;
  url: string;
  notes: string;
  tags: string;
  custom: Custom[];
  totp: TotpInput;
}

const EMPTY: Values = { title: "", username: "", password: "", url: "", notes: "", tags: "", custom: [], totp: { kind: "keep" } };

// Un `<input>` quita los saltos de línea y un `<textarea>` los convierte en `\n`: se compara ya
// normalizado, para no reescribir un campo que el usuario no ha tocado.
const oneLine = (s: string) => s.replace(/[\r\n]/g, "");
const lines = (s: string) => s.replace(/\r\n?/g, "\n");
const splitTags = (s: string) => s.split(/[,;]/).map((x) => x.trim()).filter(Boolean);

const fromData = (d: EntryData): Values => ({
  title: oneLine(d.title),
  username: oneLine(d.username),
  password: "",
  url: oneLine(d.url),
  notes: lines(d.notes),
  tags: d.tags.join(", "),
  custom: d.fields.map((f, i) => ({
    key: i,
    name: f.name,
    original: f.name,
    value: f.value === null ? null : lines(f.value),
    protected: f.protected,
  })),
  totp: { kind: "keep" },
});

/** Alta o edición de una entrada. Solo se envía lo que ha cambiado. */
export function EntryForm({ vaultId, entryId, groupId, where, upgrade, onSaved, onCancel, notify }: Props) {
  const t = useT();
  const [initial, setInitial] = useState<Values | null>(entryId ? null : EMPTY);
  const [v, setV] = useState<Values>(EMPTY);
  const [info, setInfo] = useState({ hasPassword: false, hasTotp: false });
  const [visible, setVisible] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [ask, setAsk] = useState<"discard" | "locked" | null>(null);
  const [scanning, setScanning] = useState(false);
  const [found, setFound] = useState<ScannedOtp[] | null>(null);
  const nextKey = useRef(1000);

  useEffect(() => {
    if (!entryId) return;
    let alive = true;
    api
      .entryForEdit(vaultId, entryId)
      .then((d) => {
        if (!alive) return;
        const values = fromData(d);
        setInfo({ hasPassword: d.hasPassword, hasTotp: d.hasTotp });
        setV(values);
        setInitial(values);
      })
      .catch((e) => alive && setError(errMsg(e)));
    return () => {
      alive = false;
    };
  }, [vaultId, entryId]);

  const dirty = useMemo(() => !!initial && JSON.stringify(v) !== JSON.stringify(initial), [v, initial]);
  const set = <K extends keyof Values>(k: K, value: Values[K]) => setV((x) => ({ ...x, [k]: value }));
  const setCustom = (key: number, patch: Partial<Custom>) =>
    setV((x) => ({ ...x, custom: x.custom.map((c) => (c.key === key ? { ...c, ...patch } : c)) }));

  const cancel = () => {
    if (busy) return;
    if (dirty) setAsk("discard");
    else onCancel();
  };

  function input(): EntryInput {
    const base = initial ?? EMPTY;
    const changed = <K extends "title" | "username" | "url" | "notes">(k: K) => (v[k] !== base[k] ? v[k] : null);
    return {
      title: changed("title"),
      username: changed("username"),
      url: changed("url"),
      notes: changed("notes"),
      password: v.password ? v.password : null,
      tags: v.tags !== base.tags ? splitTags(v.tags) : null,
      custom:
        JSON.stringify(v.custom) !== JSON.stringify(base.custom)
          ? v.custom.map((c) => {
              const before = base.custom.find((b) => b.key === c.key);
              return {
                name: c.name,
                original: c.original,
                value: c.original !== null && before && before.value === c.value ? null : (c.value ?? ""),
                protected: c.protected,
              };
            })
          : null,
      totp: v.totp,
    };
  }

  async function save(force = false) {
    if (busy || !initial) return;
    if (entryId && !dirty) return onCancel();
    setBusy(true);
    setError("");
    setAsk(null);
    try {
      const saved = await api.saveEntry(vaultId, entryId, entryId ? null : groupId, input(), force);
      notify(t("edit.saved"));
      onSaved(saved.tree, saved.id);
    } catch (e) {
      if ((e as { code?: string }).code === "editLocked") setAsk("locked");
      else setError(errMsg(e));
      setBusy(false);
    }
  }

  useEffect(() => {
    const h = (e: KeyboardEvent) => {
      if (e.defaultPrevented || ask || found) return;
      if (e.key === "Escape") {
        e.preventDefault();
        cancel();
      } else if ((e.ctrlKey || e.metaKey) && (e.key === "Enter" || e.key.toLowerCase() === "s")) {
        e.preventDefault();
        save();
      }
    };
    window.addEventListener("keydown", h);
    return () => window.removeEventListener("keydown", h);
  });

  async function scan() {
    setScanning(true);
    setError("");
    try {
      const codes = await api.scanQr(vaultId);
      setFound(codes);
    } catch (e) {
      setError(errMsg(e));
    }
    setScanning(false);
  }

  const pickScanned = (index: number) => {
    set("totp", { kind: "scanned", index });
    setFound(null);
  };

  const generate = (password: string) => {
    set("password", password);
    setVisible(true);
  };
  const strength = v.password ? strengthOf(estimateEntropy(v.password)) : null;

  const text = (id: "title" | "username" | "url", label: string, extra?: { autoFocus?: boolean }) => (
    <div className="field">
      <label className="label" htmlFor={`ef-${id}`}>{label}</label>
      <div className="input">
        <input id={`ef-${id}`} className="input-el" autoComplete="off" spellCheck={false} autoFocus={extra?.autoFocus} value={v[id]} onChange={(e) => set(id, e.target.value)} />
      </div>
    </div>
  );

  const totpText =
    v.totp.kind === "scanned"
      ? t("edit.totpScanned")
      : v.totp.kind === "remove"
        ? t("edit.totpRemoved")
        : info.hasTotp
          ? t("edit.totpHas")
          : t("edit.totpNone");

  return (
    <>
      <div className="head">
        <div className="vb-top">
          <button className="btn btn-icon" onClick={cancel} aria-label={t("vault.back")}>
            <IconBack /><span className="tip">{t("vault.back")}</span>
          </button>
          <div className="vb-title">
            <span className="vb-name">{t(entryId ? "edit.titleEdit" : "edit.titleNew")}</span>
            <span className="crumbs"><span className="crumb on">{where}</span></span>
          </div>
          <button className="btn btn-primary btn-sm" onClick={() => save()} disabled={busy || !initial}>
            {busy ? t("edit.saving") : t("edit.save")}
          </button>
        </div>
      </div>

      <div className="detail form">
        {error && <Alert kind="err">{error}</Alert>}
        {upgrade && <Note>{t("edit.upgradeNote")}</Note>}
        {!initial && !error && <div className="detail-loading"><span className="spin big" /></div>}
        {initial && (
          <>
            {text("title", t("edit.title"), { autoFocus: true })}
            {text("username", t("vault.username"))}

            <div className="field">
              <label className="label" htmlFor="ef-pw">{t("vault.password")}</label>
              <div className="input">
                <input
                  id="ef-pw"
                  className="input-el mono"
                  type={visible ? "text" : "password"}
                  autoComplete="new-password"
                  value={v.password}
                  placeholder={info.hasPassword ? t("edit.unchanged") : ""}
                  onChange={(e) => set("password", e.target.value)}
                />
                <button type="button" className="btn btn-icon plain" onClick={() => setVisible((x) => !x)} aria-label={t(visible ? "vault.hide" : "vault.show")} title={t(visible ? "vault.hide" : "vault.show")}>
                  {visible ? <IconEyeOff className="s16" /> : <IconEye className="s16" />}
                </button>
              </div>
              <div className="edit-row">
                <button type="button" className="btn btn-secondary btn-sm" onClick={() => generate(generatePassword())}>
                  <IconDice className="s16" /> {t("edit.generate")}
                </button>
                <button type="button" className="btn btn-ghost btn-sm" onClick={() => generate(generatePassphrase(4))}>{t("edit.generateWords")}</button>
                {strength && <span className={`help ${strength === "weak" ? "err" : strength === "fair" ? "warn" : "ok"}`}>{t(`export.strength.${strength}`)}</span>}
              </div>
            </div>

            {text("url", t("vault.url"))}

            <div className="field">
              <span className="label">{t("vault.totp")}</span>
              <span className="help">{totpText}</span>
              <div className="edit-row">
                <button type="button" className="btn btn-secondary btn-sm" onClick={scan} disabled={scanning}>{t("edit.totpScan")}</button>
                <button type="button" className="btn btn-ghost btn-sm" onClick={() => set("totp", { kind: "manual", secret: "" })}>{t("edit.totpManual")}</button>
                {v.totp.kind !== "keep" ? (
                  <button type="button" className="btn btn-ghost btn-sm" onClick={() => set("totp", { kind: "keep" })}>{t("edit.totpUndo")}</button>
                ) : (
                  info.hasTotp && <button type="button" className="btn btn-danger btn-sm" onClick={() => set("totp", { kind: "remove" })}>{t("edit.totpRemove")}</button>
                )}
              </div>
              {v.totp.kind === "manual" && (
                <div className="input">
                  <input className="input-el mono" autoFocus autoComplete="off" spellCheck={false} aria-label={t("edit.totpManual")} placeholder={t("edit.totpManualPh")} value={v.totp.secret} onChange={(e) => set("totp", { kind: "manual", secret: e.target.value })} />
                </div>
              )}
            </div>

            <div className="field">
              <label className="label" htmlFor="ef-notes">{t("vault.notes")}</label>
              <textarea id="ef-notes" className="edit-area" rows={6} spellCheck={false} value={v.notes} onChange={(e) => set("notes", e.target.value)} />
            </div>

            <div className="field">
              <label className="label" htmlFor="ef-tags">{t("vault.tags")}</label>
              <div className="input">
                <input id="ef-tags" className="input-el" autoComplete="off" placeholder={t("edit.tagsPh")} value={v.tags} onChange={(e) => set("tags", e.target.value)} />
              </div>
            </div>

            <div className="field">
              <span className="label">{t("edit.custom")}</span>
              {v.custom.map((c) => (
                <div key={c.key} className="edit-custom">
                  <div className="input-row">
                    <div className="input">
                      <input className="input-el" autoComplete="off" spellCheck={false} aria-label={t("edit.fieldName")} placeholder={t("edit.fieldName")} value={c.name} onChange={(e) => setCustom(c.key, { name: e.target.value })} />
                    </div>
                    <button type="button" className="btn btn-icon plain" onClick={() => set("custom", v.custom.filter((x) => x.key !== c.key))} aria-label={t("edit.fieldRemove")} title={t("edit.fieldRemove")}>
                      <IconX className="s16" />
                    </button>
                  </div>
                  <div className="input">
                    <input
                      className="input-el mono"
                      type={c.protected ? "password" : "text"}
                      autoComplete="new-password"
                      spellCheck={false}
                      aria-label={t("edit.fieldValue")}
                      placeholder={c.value === null ? t("edit.unchanged") : t("edit.fieldValue")}
                      // Un valor de varias líneas no cabe en un `<input>`: se deja como está.
                      readOnly={!!c.value?.includes("\n")}
                      value={c.value === null ? "" : oneLine(c.value)}
                      onChange={(e) => setCustom(c.key, { value: e.target.value })}
                    />
                  </div>
                  <Check checked={c.protected} onChange={(p) => setCustom(c.key, { protected: p })}>{t("edit.fieldProtected")}</Check>
                </div>
              ))}
              <button type="button" className="btn btn-ghost btn-sm edit-add" onClick={() => set("custom", [...v.custom, { key: nextKey.current++, name: "", original: null, value: "", protected: false }])}>
                <IconPlus className="s16" /> {t("edit.fieldAdd")}
              </button>
            </div>
          </>
        )}
      </div>

      <div className="kbd-hint">
        <span><kbd>Ctrl</kbd> <kbd>S</kbd> {t("edit.save")}</span>
        <span><kbd>Esc</kbd> {t("common.cancel")}</span>
      </div>

      {found && (
        <Modal title={t("edit.qrTitle")} command="totp scan" onClose={() => setFound(null)}>
          <Note>{t("edit.qrNote")}</Note>
          <div className="results">
            <div className="results-list">
              {found.map((c, i) => (
                <button key={i} type="button" className="res res-btn" onClick={() => pickScanned(i)}>
                  <span className="res-txt">
                    <span className="res-name">{[c.issuer, c.account].filter(Boolean).join(" · ") || t("vault.untitled")}</span>
                    <span className="res-name mono">{c.code}</span>
                  </span>
                </button>
              ))}
            </div>
          </div>
        </Modal>
      )}

      {ask && (
        <Modal
          title={t(ask === "discard" ? "edit.discardTitle" : "edit.lockedTitle")}
          onClose={() => setAsk(null)}
          footer={
            <>
              <span className="grow" />
              <button className="btn btn-ghost" autoFocus onClick={() => setAsk(null)}>{t("common.cancel")}</button>
              {ask === "discard" ? (
                <button className="btn btn-danger" onClick={onCancel}>{t("edit.discard")}</button>
              ) : (
                <button className="btn btn-primary" onClick={() => save(true)}>{t("edit.saveAnyway")}</button>
              )}
            </>
          }
        >
          <Alert kind="warn">{t(ask === "discard" ? "edit.discardText" : "edit.lockedText")}</Alert>
        </Modal>
      )}
    </>
  );
}
