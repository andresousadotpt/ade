import type { CodeAccount } from "@ade/client";
import { asWhom } from "./account-words.ts";
import { AppIcon } from "./app-icon.tsx";
import { Icon } from "./icons.tsx";
import { Menu } from "./menu.tsx";

/** Takes another one of the accounts that can do it. */
export function AccountMenu({ accounts, account, pick }: { accounts: CodeAccount[]; account: CodeAccount; pick: (account: CodeAccount) => void }) {
  return (
    <Menu testId="request-account" className="secondary" button="Change">
      {(close) => (
        <div role="menu" aria-label="Account" className="menu-items">
          {accounts.map((one) => (
            <button key={one.id} type="button" role="menuitemradio" aria-checked={one === account} data-testid="request-account-choice" onClick={() => { pick(one); close(); }}>
              <AppIcon app={one.kind} /><span>{asWhom(one)}</span>{one === account && <Icon name="check" />}
            </button>
          ))}
        </div>
      )}
    </Menu>
  );
}
