/** Copies text after a click of the user. The page has no right to use the clipboard by itself. */
export function copyText(text: string): boolean {
  const line = document.createElement("textarea");
  line.className = "only-read";
  line.value = text;
  const before = document.activeElement;
  document.body.append(line);
  line.select();
  const copied = document.execCommand("copy");
  line.remove();
  if (before instanceof HTMLElement) before.focus();
  return copied;
}
