import { useState } from "react";
import { copyText } from "./copy.ts";

/** Says that it did it. `label` is for a screen reader, when the words alone say too little. */
export function CopyButton({ text, label, testId, children = "Copy" }: { text: string; label?: string; testId?: string; children?: string }) {
  const [copied, setCopied] = useState(false);
  return <button type="button" className="secondary" data-testid={testId} aria-label={copied ? undefined : label} onClick={() => setCopied(copyText(text))}>{copied ? "Copied" : children}</button>;
}
