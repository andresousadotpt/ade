import { useSyncExternalStore } from "react";
import { Dialog } from "../src/dialog.tsx";
import { AS_IT_IS, getKeyQuestion, subscribeKeyQuestion } from "../src/key-check.ts";
import { Icon } from "../src/icons.tsx";

/** Asks what to do with the keys in a message. A phone can't save a secret: its door has no such request. */
export function KeyWarning() {
  const question = useSyncExternalStore(subscribeKeyQuestion, getKeyQuestion);
  if (!question) return null;
  const { found, send, back } = question;
  const many = found.length > 1;
  return (
    <Dialog name="key-warning" title={`This message seems to hold ${many ? `${found.length} keys` : "a key"}`} about={`The agent and its provider would see ${many ? "them" : "it"}, and the chat keeps ${many ? "them" : "it"}`} close={back}>
      <ul className="found-keys">
        {found.map(({ service }, i) => <li key={i} data-testid="key-found"><Icon name="key" /><span>{service}</span></li>)}
      </ul>
      <p className="form-note">You can save {many ? "them as secrets" : "it as a secret"} on your computer. ADE can miss keys, so look at what you send.</p>
      <button type="button" className="primary" data-testid="key-back" onClick={back}>Go back</button>
      <button type="button" className="secondary" data-testid="key-send" onClick={() => send(AS_IT_IS)}>Send as it is</button>
    </Dialog>
  );
}
