import { useEffect, useRef, useState } from "react";
import { EntryVersion } from "../api";
import { Key, useT } from "../i18n";
import { IconCopy, IconEye, IconEyeOff } from "./Icons";

const REVEAL_MS = 10_000;

/** Nombre visible de un dato a partir de su código (`password`, `custom:<nombre>`…). */
export function useFieldName() {
  const t = useT();
  return (code: string) => {
    if (code.startsWith("custom:")) return code.slice(7);
    const keys: Record<string, Key> = {
      title: "edit.title",
      username: "vault.username",
      password: "vault.password",
      url: "vault.url",
      notes: "vault.notes",
      totp: "vault.totp",
      tags: "vault.tags",
      attachments: "vault.attachments",
    };
    return keys[code] ? t(keys[code]) : code;
  };
}

interface Props {
  data: EntryVersion;
  reveal: (field: string) => Promise<string>;
  copy: (field: string) => void;
  onError: (e: unknown) => void;
  /** Con un diálogo encima, las teclas no actúan. */
  active: boolean;
  /** Avisa de qué dato está resaltado, para la barra inferior. */
  onFocus?: (field: Focused | null) => void;
}

export interface Focused {
  secret: boolean;
  shown: boolean;
  copy: () => void;
  toggle: () => void;
}

/** Datos de una entrada solo para consultarlos (versiones antiguas y papelera). Lo distinto de ahora, en color. */
export function EntryData({ data, reveal, copy, onError, active, onFocus }: Props) {
  const t = useT();
  const fieldName = useFieldName();
  const [shown, setShown] = useState<Record<string, string>>({});
  const timers = useRef<number[]>([]);
  useEffect(() => () => timers.current.forEach((id) => window.clearTimeout(id)), []);

  const toggle = async (field: string) => {
    const hide = () =>
      setShown((s) => {
        const { [field]: _gone, ...rest } = s;
        return rest;
      });
    if (field in shown) return hide();
    try {
      const value = await reveal(field);
      setShown((s) => ({ ...s, [field]: value }));
      timers.current.push(window.setTimeout(hide, REVEAL_MS));
    } catch (e) {
      onError(e);
    }
  };

  const secrets = [...(data.hasPassword ? ["password"] : []), ...data.fields.filter((f) => f.protected).map((f) => `custom:${f.name}`)];
  // En el orden en que se ven.
  const order = [
    ...(data.username ? ["username"] : []),
    ...(data.hasPassword ? ["password"] : []),
    ...(data.url ? ["url"] : []),
    ...data.fields.filter((f) => f.protected || f.value).map((f) => `custom:${f.name}`),
  ];
  const [fi, setFi] = useState<string | null>(null);

  useEffect(() => {
    if (!active) return;
    const h = (e: KeyboardEvent) => {
      if (e.defaultPrevented || e.ctrlKey || e.altKey || e.metaKey) return;
      const key = e.key.toLowerCase();
      if ((key === "arrowdown" || key === "arrowup") && order.length) {
        e.preventDefault();
        const i = fi ? order.indexOf(fi) : -1;
        const step = key === "arrowdown" ? 1 : -1;
        const next = order[i < 0 ? (step > 0 ? 0 : order.length - 1) : Math.min(order.length - 1, Math.max(0, i + step))];
        setFi(next);
        document.querySelector(`[data-fid="${CSS.escape(next)}"]`)?.scrollIntoView({ block: "nearest" });
      } else if (key === "c" && fi) {
        e.preventDefault();
        copy(fi);
      } else if ((key === "v" || key === "enter") && fi && secrets.includes(fi)) {
        e.preventDefault();
        toggle(fi);
      }
    };
    window.addEventListener("keydown", h);
    return () => window.removeEventListener("keydown", h);
  });

  const isShown = !!fi && fi in shown;
  useEffect(() => {
    onFocus?.(fi ? { secret: secrets.includes(fi), shown: isShown, copy: () => copy(fi), toggle: () => toggle(fi) } : null);
  }, [fi, isShown]); // eslint-disable-line react-hooks/exhaustive-deps

  const fcls = (code: string) => `fld ${fi === code ? "is-focus" : ""}`;

  const copyBtn = (field: string) => (
    <button className="btn btn-icon plain" onClick={() => copy(field)} aria-label={t("vault.copy")} title={t("vault.copy")}><IconCopy className="s16" /></button>
  );

  const label = (code: string) => <span className={`fld-label ${data.differs.includes(code) ? "diff" : ""}`}>{fieldName(code)}</span>;

  const plain = (code: string, value: string, copyable: boolean) =>
    (value || data.differs.includes(code)) && (
      <div className={fcls(code)} data-fid={code} key={code}>
        {label(code)}
        <div className="fld-row">
          <span className="fld-val">{value || t("history.empty")}</span>
          {copyable && value && copyBtn(code)}
        </div>
      </div>
    );

  const hidden = (code: string) => (
    <div className={fcls(code)} data-fid={code} key={code}>
      {label(code)}
      <div className="fld-row">
        <span className={`fld-val mono ${code in shown ? "" : "dots"}`}>{shown[code] ?? "••••••••••"}</span>
        <button className="btn btn-icon plain" onClick={() => toggle(code)} aria-label={t(code in shown ? "vault.hide" : "vault.show")} title={t(code in shown ? "vault.hide" : "vault.show")}>
          {code in shown ? <IconEyeOff className="s16" /> : <IconEye className="s16" />}
        </button>
        {copyBtn(code)}
      </div>
    </div>
  );

  return (
    <>
      {plain("title", data.title, false)}
      {plain("username", data.username, true)}
      {data.hasPassword ? hidden("password") : plain("password", "", false)}
      {plain("url", data.url, true)}
      {plain("totp", data.hasTotp ? t("history.hasTotp") : "", false)}
      {data.fields.map((f) => (f.protected ? hidden(`custom:${f.name}`) : plain(`custom:${f.name}`, f.value ?? "", true)))}
      {plain("tags", data.tags.join(", "), false)}
      {(data.notes || data.differs.includes("notes")) && (
        <div className="fld">
          {label("notes")}
          <pre className="notes-plain">{data.notes || t("history.empty")}</pre>
        </div>
      )}
      {plain("attachments", data.attachments.join(", "), false)}
    </>
  );
}
