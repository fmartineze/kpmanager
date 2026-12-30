import { useEffect, useState } from "react";

/** ↑ ↓ para recorrer una lista de `count` elementos y las teclas de `keys` para actuar sobre el resaltado. */
export function useListKeys(active: boolean, count: number, keys: (key: string, index: number) => boolean) {
  const [cursor, setCursor] = useState(0);
  const cur = Math.min(cursor, count - 1);

  useEffect(() => {
    if (!active) return;
    const h = (e: KeyboardEvent) => {
      if (e.defaultPrevented || e.ctrlKey || e.altKey || e.metaKey) return;
      if ((e.key === "ArrowDown" || e.key === "ArrowUp") && count) {
        e.preventDefault();
        setCursor((c) => (Math.min(c, count - 1) + (e.key === "ArrowDown" ? 1 : -1) + count) % count);
      } else if (keys(e.key, cur)) {
        // preventDefault: un Enter atendido aquí no debe pulsar además el botón que tenga el foco.
        e.preventDefault();
      }
    };
    window.addEventListener("keydown", h);
    return () => window.removeEventListener("keydown", h);
  });

  useEffect(() => {
    if (active) document.querySelector(`[data-nav="${cur}"]`)?.scrollIntoView({ block: "nearest" });
  }, [active, cur]);

  return [cur, setCursor] as const;
}
