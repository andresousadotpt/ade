import type { ClientMessage, SignInMethod, SignInState } from "./protocol.ts";

/** What a dialog shows. A new object after each change. */
export type SignIn = {
  readonly state: SignInState;
  /** The server has not answered the last request. */
  readonly waiting: boolean;
  /** Why the server refused the last request. */
  readonly problem: string;
  /** The terminal of the method that runs, or that ran last. */
  readonly termId: number | undefined;
};

const OFFLINE = "The server is not connected";
const INTERRUPTED = "The connection was lost, and the sign-in ended with it. Nothing was started again";

const over = ({ step }: SignInState) => step === "done" || step === "closed";

/**
 * Open sign-ins, by agent. They live in memory only: nothing here may be saved or logged.
 *
 * A sign-in belongs to its connection. After a drop it is closed, and only the user starts it again.
 */
export class SignIns {
  #send: (message: ClientMessage) => boolean;
  #changed: () => void;
  #open = new Map<string, SignIn>();
  /** Closed here, but the server has not said so yet. Until then, its messages are about the old one. */
  #closing = new Set<string>();

  constructor(send: (message: ClientMessage) => boolean, changed: () => void) {
    this.#send = send;
    this.#changed = changed;
  }

  get = (agent: string): SignIn | undefined => this.#open.get(agent);

  open(agent: string): void {
    const old = this.#open.get(agent);
    if (old && !over(old.state)) return;
    const sent = this.#send({ type: "sign_in_open", agent });
    this.#open.set(agent, { state: sent ? { step: "starting" } : { step: "closed", error: OFFLINE }, waiting: sent, problem: "", termId: undefined });
    this.#changed();
  }

  /** Runs a method. Call this only for a click of the user. */
  start(agent: string, method: SignInMethod, terminal?: { termId: number; cols: number; rows: number }): void {
    const { state } = this.#open.get(agent) ?? {};
    if (state?.step !== "choose" || method.refused !== null || (method.type === "terminal") !== (terminal !== undefined)) return;
    this.#ask(agent, { type: "sign_in_start", agent, methodId: method.id, ...terminal }, terminal?.termId);
  }

  /** `accept` means that the page was opened, not that the login is finished. */
  answerLink(agent: string, linkId: string, accept: boolean): void {
    const { state } = this.#open.get(agent) ?? {};
    if (state?.step === "working" && state.link?.id === linkId) this.#send({ type: "sign_in_link", agent, linkId, accept });
  }

  cancel(agent: string): void {
    this.#ask(agent, { type: "sign_in_cancel", agent });
  }

  signOut(agent: string): void {
    this.#ask(agent, { type: "sign_out", agent });
  }

  close(agent: string): void {
    const old = this.#open.get(agent);
    if (!old) return;
    this.#open.delete(agent);
    if (!over(old.state) && this.#send({ type: "sign_in_close", agent })) this.#closing.add(agent);
    this.#changed();
  }

  #ask(agent: string, message: ClientMessage, termId?: number): void {
    const old = this.#open.get(agent);
    if (!old || over(old.state) || !this.#send(message)) return;
    this.#open.set(agent, { ...old, waiting: true, problem: "", termId: termId ?? old.termId });
    this.#changed();
  }

  received(agent: string, state: SignInState): void {
    if (this.#closing.has(agent)) {
      if (over(state)) {
        this.#closing.delete(agent);
        return;
      }
      if (state.step !== "starting") return;
      // The start of the next one.
      this.#closing.delete(agent);
    }
    const old = this.#open.get(agent);
    if (!old) return;
    this.#open.set(agent, { ...old, state, waiting: false, problem: "" });
    this.#changed();
  }

  /** Only the last request can be refused. An error about an older terminal, or one that comes too late, changes nothing. */
  refused(agent: string, message: string, termId?: number): void {
    const old = this.#open.get(agent);
    if (!old?.waiting || (termId !== undefined && termId !== old.termId)) return;
    const state: SignInState = old.state.step === "starting" ? { step: "closed", error: message } : old.state;
    this.#open.set(agent, { ...old, state, waiting: false, problem: message });
    this.#changed();
  }

  disconnected(): void {
    this.#closing.clear();
    for (const [agent, old] of this.#open) {
      if (!over(old.state)) this.#open.set(agent, { state: { step: "closed", error: INTERRUPTED }, waiting: false, problem: "", termId: old.termId });
    }
  }
}
