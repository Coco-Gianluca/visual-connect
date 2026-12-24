import { useEffect, useRef } from "react";
import type { Device } from "./api";
import Search from "./Search";
import { t } from "./i18n";

interface Props { known: string[]; onAdd: (devices: Device[]) => void; onManual: () => void; onClose: () => void }

export default function SearchDialog({ onClose, ...rest }: Props) {
  const ref = useRef<HTMLDialogElement>(null);
  useEffect(() => { if (!ref.current?.open) ref.current?.showModal(); }, []);
  return (
    <dialog ref={ref} className="search" onClose={onClose} aria-label={t("Computer suchen", "Find computers")}>
      <button className="link close" onClick={onClose}>{t("Schliessen", "Close")}</button>
      <Search {...rest} />
    </dialog>
  );
}
