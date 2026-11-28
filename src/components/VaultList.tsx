import { useEffect, useRef, useState } from "react";
import { Vault } from "../api";
import { useT } from "../i18n";
import { Avatar, mix, pad2, reducedMotion } from "./Console";
import { IconEdit, IconStar } from "./Icons";

export type OpenState = { id: string; phase: "opening" | "done" } | null;

interface Props {
  vaults: Vault[];
  total: number;
  query: string;
  /** Etiqueta activa en el filtro (null = todas). */
  tag: string | null;
  opening: OpenState;
  /** Fila seleccionada (la sigue ↑ ↓ y el ratón). */
  cursor: number;
  onCursor: (i: number) => void;
  onToggleFavorite: (v: Vault) => void;
  onOpen: (v: Vault) => void;
  /** Abre directamente en KeePassXC (Shift+Enter o Shift+clic). */
  onOpenKeepass: (v: Vault) => void;
  onEdit: (v: Vault) => void;
  onAdd: () => void;
  onScan: () => void;
  onClear: () => void;
}

/**
 * Progreso de la apertura. Va atado al proceso real, que no informa de su avance: sube deprisa al principio y se
 * frena antes del 100 % (indeterminado en la práctica) hasta que el proceso termina.
 */
function useOpeningProgress(active: boolean): number {
  const [p, setP] = useState(0);
  useEffect(() => {
    if (!active) {
      setP(0);
      return;
    }
    const t0 = Date.now();
    const id = window.setInterval(() => setP(Math.min(0.94, 1 - Math.exp(-(Date.now() - t0) / 700))), 45);
    return () => window.clearInterval(id);
  }, [active]);
  return p;
}

const ASCII = "┌──────────────┐\n│  ∅   .kdbx   │\n└──────────────┘";

export function VaultList({ vaults, total, query, tag, opening, cursor, onCursor, onToggleFavorite, onOpen, onOpenKeepass, onEdit, onAdd, onScan, onClear }: Props) {
  const t = useT();
  const listRef = useRef<HTMLDivElement>(null);
  const prog = useOpeningProgress(opening?.phase === "opening");

  // Mantiene visible la fila seleccionada al moverse con las flechas.
  useEffect(() => {
    if (cursor >= 0) listRef.current?.querySelector(`[data-idx="${cursor}"]`)?.scrollIntoView({ block: "nearest" });
  }, [cursor]);

  if (total === 0) {
    return (
      <div className="empty">
        <pre className="ascii glow" aria-hidden="true">{ASCII}</pre>
        <h2>{t("list.emptyTitle")}</h2>
        <p className="lede">{t("c.emptyText")}</p>
        <div className="btns">
          <button className="btn pri" onClick={onAdd}><span className="kh">N</span>{t("c.addVault")}</button>
          <button className="btn" onClick={onScan}><span className="kh">S</span>{t("c.scanFolder")}</button>
        </div>
      </div>
    );
  }
  if (vaults.length === 0) {
    return (
      <div className="list">
        <div className="nores">
          <span className="e">{t("c.noMatch")}</span>
          <span>{query.trim() ? t("c.noMatchQ", { q: query.trim() }) : t("c.noMatchTag", { tag: tag ?? "" })}</span>
          <button onClick={onClear}>{t("c.clearEsc")}</button>
        </div>
      </div>
    );
  }
  return (
    <div className="list" role="listbox" aria-label={t("c.listLabel")} ref={listRef}>
      {vaults.map((v, i) => {
        const phase = opening?.id === v.id ? opening.phase : null;
        const sel = i === cursor && !opening;
        const cls = phase === "opening" ? "opening" : phase === "done" ? "open" : opening ? "off" : sel ? "sel" : "";
        let label = v.client;
        if (phase === "opening" && !reducedMotion()) {
          const [a, b] = mix(v.client, Math.floor(prog * v.client.length));
          label = a + b;
        }
        return (
          <div
            key={v.id}
            data-idx={i}
            className={`r ${cls}`}
            role="option"
            aria-selected={sel}
            onMouseEnter={() => !opening && i !== cursor && onCursor(i)}
          >
            <button
              className="rm"
              onClick={(e) => (e.shiftKey ? onOpenKeepass(v) : onOpen(v))}
              disabled={!!opening}
              aria-label={t("c.openAria", { name: v.client })}
              title={v.tags.length ? `${v.path}\n#${v.tags.join(" #")}` : v.path}
            >
              <span className="car" aria-hidden="true">▸</span>
              <Avatar name={v.client} />
              <span className="nm">{label}</span>
              {v.tags.length > 0 && !phase && !sel && (
                <span className="row-tags">
                  {/* Solo la primera: con más, el nombre del cliente (lo importante) se recortaría demasiado */}
                  <span className="tag-badge">{v.tags[0]}</span>
                  {v.tags.length > 1 && <span className="tag-badge more">+{v.tags.length - 1}</span>}
                </span>
              )}
              {phase === "opening" && <span className="st">{pad2(Math.round(prog * 100))}%</span>}
              {phase === "done" && <span className="st glow">{t("c.opened")}</span>}
              {sel && <span className="hint">{t("c.open")}</span>}
            </button>
            <button
              className={`ed fav ${v.favorite ? "on" : ""}`}
              onClick={(e) => { e.stopPropagation(); onToggleFavorite(v); }}
              aria-label={v.favorite ? t("list.favRemove", { name: v.client }) : t("list.favAdd", { name: v.client })}
              aria-pressed={v.favorite}
              title={v.favorite ? t("list.favTitleOff") : t("list.favTitle")}
              disabled={!!opening}
            >
              <IconStar />
            </button>
            <button className="ed" onClick={(e) => { e.stopPropagation(); onEdit(v); }} aria-label={t("list.editAria", { name: v.client })} title={t("list.edit")} disabled={!!opening}>
              <IconEdit />
            </button>
            {phase === "opening" && <span className="pbar" style={{ width: `${Math.round(prog * 100)}%` }} />}
          </div>
        );
      })}
    </div>
  );
}
