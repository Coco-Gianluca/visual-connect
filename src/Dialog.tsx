import { useEffect, useRef, type ReactNode } from "react";

/** Ein Fenster über der App. Escape schliesst es. */
export default function Dialog({ title, wide, onClose, children }: { title: string; wide?: boolean; onClose: () => void; children: ReactNode }) {
  const ref = useRef<HTMLDialogElement>(null);
  useEffect(() => {
    if (!ref.current?.open) ref.current?.showModal();
    // Der Browser wählt sonst den ersten Knopf.
    ref.current?.querySelector<HTMLElement>("[data-first], input:not([type=checkbox]), textarea")?.focus();
  }, []);
  return (
    <dialog ref={ref} className={wide ? "plain wide" : "plain"} onClose={onClose} aria-label={title}>
      <h2>{title}</h2>
      {children}
    </dialog>
  );
}
