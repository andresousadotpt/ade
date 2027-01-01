import { useState } from "react";
import { copyText } from "./copy.ts";
import { carryCommand } from "./server-words.ts";

/** ADE's port is open on its own computer only. What makes it reachable for others is a decision of the user. */
export function CarryHelp({ port, at, where }: { port: number; /** The port in the address of that computer. */ at?: number; /** The name of another computer that has the port. */ where?: string }) {
  const [copied, setCopied] = useState(false);
  const command = carryCommand(port, at);
  return (
    <div className="terminal-help carry-help">
      <p className="settings-note">Port {port} is open on {where ?? "this computer"} only. To reach it from another computer, something has to carry it there and encrypt it. In a Tailscale network, this command does that{where && ` when you run it on ${where}`}. ADE doesn't run it.</p>
      <div className="terminal-line">
        <code className="copy-path">{command}</code>
        <button type="button" className="secondary" onClick={() => setCopied(copyText(command))}>{copied ? "Copied" : "Copy"}</button>
      </div>
    </div>
  );
}
