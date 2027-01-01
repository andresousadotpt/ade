// Seals a value for a server, here in the page. Only that server can open it. docs/server-variables.md is the contract.

export type Label = { id: string; name: string; kind: "plain" | "secret"; /** The key of the project on that server. */ project: string | null; environment: "development" | "staging" | null };

/** The same form as `random_id` of the server. */
export const newId = (): string => [...crypto.getRandomValues(new Uint8Array(8))].map((byte) => byte.toString(16).padStart(2, "0")).join("");

/** One line of JSON, a new line, and the value. The server stores this text as it is. */
export async function seal(recipient: string, label: Label, value: string): Promise<string> {
  // Only whoever saves a variable needs the code for this.
  const { Encrypter } = await import("age-encryption");
  const { id, name, kind, project, environment } = label;
  const sealing = new Encrypter();
  sealing.addRecipient(recipient);
  const sealed = await sealing.encrypt(`${JSON.stringify({ id, name, kind, project, environment })}\n${value}`);
  let text = "";
  for (let i = 0; i < sealed.length; i += 8_192) text += String.fromCharCode(...sealed.subarray(i, i + 8_192));
  return btoa(text);
}
