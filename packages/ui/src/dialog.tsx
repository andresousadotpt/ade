import { useEffect, useLayoutEffect, useRef, type ReactNode } from "react";
import { createPortal } from "react-dom";
import { Icon } from "./icons.tsx";

/** The top of each dialog. `picture`: the logo of what it is about. */
export function DialogHead({ id, title, about, name, picture, close }: { id: string; title: string; about: string; name: string; picture?: ReactNode; close: () => void }) {
  return (
    <header>
      {picture}
      <div>
        <h2 id={id}>{title}</h2>
        <p>{about}</p>
      </div>
      <button type="button" className="icon-button" aria-label="Close" data-testid={`${name}-close`} onClick={close}><Icon name="close" size={18} /></button>
    </header>
  );
}

/**
 * A modal dialog. Escape and the back button of a phone close it, and the focus goes back to where it was. It is not
 * inside the page that opens it, so the styles of that page don't count here. `wide`: for a table or a form with more columns.
 */
export function Dialog({ title, about, name, picture, wide = false, close, children }: { title: string; about: string; name: string; picture?: ReactNode; wide?: boolean; close: () => void; children: ReactNode }) {
  const dialog = useRef<HTMLDialogElement>(null);
  const id = `${name}-title`;
  useLayoutEffect(() => {
    const element = dialog.current!;
    const before = document.activeElement;
    element.showModal();
    element.focus();
    return () => {
      element.close();
      if (before instanceof HTMLElement && before.isConnected) before.focus();
    };
  }, []);
  // What had the focus may be gone.
  useEffect(() => {
    if (!dialog.current!.contains(document.activeElement)) dialog.current!.focus();
  });
  return createPortal(
    <dialog
      ref={dialog} className={wide ? "dialog medium" : "dialog"} data-testid={name} aria-labelledby={id} tabIndex={-1}
      // React takes it away. If the browser also closes it, it could not open again.
      onCancel={(event) => { event.preventDefault(); close(); }} onClose={close}
    >
      <DialogHead id={id} title={title} about={about} name={name} picture={picture} close={close} />
      {children}
    </dialog>,
    document.body,
  );
}
