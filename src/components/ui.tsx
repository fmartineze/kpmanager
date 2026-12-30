import { ReactNode } from "react";

/** Casilla del sistema de diseño: `[x]` / `[ ]` en texto, con el `<input>` real oculto para el teclado y los lectores. */
export function Check({
  checked,
  onChange,
  disabled,
  children,
}: {
  checked: boolean;
  onChange: (v: boolean) => void;
  disabled?: boolean;
  children?: ReactNode;
}) {
  return (
    <label className="check">
      <input type="checkbox" checked={checked} disabled={disabled} onChange={(e) => onChange(e.target.checked)} />
      <Box on={checked} disabled={disabled} />
      {children}
    </label>
  );
}

export const Box = ({ on, disabled, danger }: { on: boolean; disabled?: boolean; danger?: boolean }) => (
  <span className={`box ${on ? "on" : ""} ${disabled ? "is-disabled" : ""} ${danger ? "danger" : ""}`} aria-hidden="true">
    {on ? "[x]" : "[ ]"}
  </span>
);

const TAG = { ok: "[ OK ]", err: "[FAIL]", info: "[ .. ]", warn: "[WARN]" } as const;

/** Mensaje con prefijo de estado: `[ OK ]` éxito · `[FAIL]` error · `[ .. ]` información · `[WARN]` advertencia. */
export function Alert({ kind, children }: { kind: "ok" | "err" | "info" | "warn"; children: ReactNode }) {
  return (
    <div className={`box-msg ${kind}`} role={kind === "err" ? "alert" : "status"}>
      <span className="tg">{TAG[kind]}</span>
      <div>{children}</div>
    </div>
  );
}

/** Nota aclaratoria, como un comentario de consola. */
export const Note = ({ children }: { children: ReactNode }) => (
  <div className="note">
    <span className="tg" aria-hidden="true">#</span>
    <div>{children}</div>
  </div>
);

/** Selector de una opción entre pocas (tema, idioma). */
export function Segmented<T extends string>({
  value,
  options,
  onChange,
  label,
}: {
  value: T;
  options: { value: T; label: string }[];
  onChange: (v: T) => void;
  label: string;
}) {
  return (
    <div className="seg" role="radiogroup" aria-label={label}>
      {options.map((o) => (
        <button
          key={o.value}
          type="button"
          role="radio"
          aria-checked={o.value === value}
          className={`seg-btn ${o.value === value ? "on" : ""}`}
          onClick={() => onChange(o.value)}
        >
          {o.label}
        </button>
      ))}
    </div>
  );
}
