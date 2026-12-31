/**
 * Everything that changes the screen goes through here, so that one frame has one update.
 *
 * Animation frames stop when a window is hidden. A slow timer then takes over, so work still
 * happens, only less often.
 */
export type FrameHost = {
  requestFrame: (run: () => void) => number;
  cancelFrame: (id: number) => void;
};

const HIDDEN_INTERVAL = 500;

const browserHost: FrameHost = {
  requestFrame: (run) => requestAnimationFrame(run),
  cancelFrame: (id) => cancelAnimationFrame(id),
};

export class FrameLoop {
  #host: FrameHost;
  #work: () => void;
  #frame: number | undefined;
  #timer: ReturnType<typeof setTimeout> | undefined;

  constructor(work: () => void, host: FrameHost = browserHost) {
    this.#work = work;
    this.#host = host;
  }

  request = (): void => {
    if (this.#frame !== undefined) return;
    this.#frame = this.#host.requestFrame(this.#run);
    this.#timer = setTimeout(this.#run, HIDDEN_INTERVAL);
  };

  #run = (): void => {
    if (this.#frame !== undefined) this.#host.cancelFrame(this.#frame);
    clearTimeout(this.#timer);
    this.#frame = undefined;
    this.#work();
  };
}
