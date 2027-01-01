import { useEffect, useLayoutEffect, useRef, type ReactNode } from "react";

/** A modal dialog. Escape and the back button of a phone close it, and the focus goes back to where it was. */
export function Dialog({ title, about, name, close, children }: { title: string; about: string; name: string; close: () => void; children: ReactNode }) {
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
  return (
    <dialog
      ref={dialog} className="dialog" data-testid={name} aria-labelledby={id} tabIndex={-1}
      // React takes it away. If the browser also closes it, it could not open again.
      onCancel={(event) => { event.preventDefault(); close(); }} onClose={close}
    >
      <header>
        <div>
          <h2 id={id}>{title}</h2>
          <p>{about}</p>
        </div>
        <button type="button" className="quiet-button" aria-label="Close" data-testid={`${name}-close`} onClick={close}>×</button>
      </header>
      {children}
    </dialog>
  );
}
