export interface Tool {
  /** Tecla que hace lo mismo que el botón. */
  k: string;
  label: string;
  onClick: () => void;
  pri?: boolean;
  danger?: boolean;
  disabled?: boolean;
  title?: string;
}

/** Barra inferior: acciones y atajos juntos; cada botón muestra su tecla. */
export function Toolbar({ items }: { items: (Tool | false | null | undefined)[] }) {
  const tools = items.filter((x): x is Tool => !!x);
  if (!tools.length) return null;
  return (
    <div className="toolbar" role="toolbar">
      {tools.map((x) => (
        <button
          key={x.k + x.label}
          type="button"
          className={`tool ${x.pri ? "pri" : ""} ${x.danger ? "danger" : ""}`}
          onClick={x.onClick}
          disabled={x.disabled}
          title={x.title}
          // Pulsar con el ratón no mueve el foco: la búsqueda y el campo resaltado se conservan.
          onMouseDown={(e) => e.preventDefault()}
        >
          <kbd>{x.k}</kbd>
          <span>{x.label}</span>
        </button>
      ))}
    </div>
  );
}
