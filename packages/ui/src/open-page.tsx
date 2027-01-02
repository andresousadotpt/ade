import { useState } from "react";
import { Icon } from "./icons.tsx";

/** A page on the web, in the browser of the user. */
export function OpenPage({ address, testId, children }: { address: string; testId: string; children: string }) {
  const [failed, setFailed] = useState(false);
  const open = () => {
    setFailed(false);
    window.ade!.openLink(address).then((opened) => setFailed(!opened), () => setFailed(true));
  };
  return <button type="button" className="quiet-button with-icon" data-testid={testId} data-address={address} onClick={open}><Icon name="outside" />{failed ? "The page could not be opened" : children}</button>;
}
