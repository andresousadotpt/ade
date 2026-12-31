/** Frames to go on after the last scroll event. A wheel sends fewer events than a fast display has frames. */
const FRAMES = 4;

/**
 * Makes every page frame change something while the user scrolls.
 *
 * Chromium waits a moment for a late wheel event in each frame. If the page's previous frame changed
 * nothing, it then goes on without the page, and often misses the frame on screen too. That cost 1 to 5%
 * of the frames on a 144 Hz display, with an idle main thread. Moving one invisible pixel avoids it.
 * Turning Chromium's wait off (WaitForLateScrollEvents) also works, but made scrolling 2 ms slower to react.
 */
export class ScrollPulse {
  #dot = document.createElement("div");
  #left = 0;
  #frame: number | undefined;
  #on = false;

  constructor(parent: HTMLElement) {
    this.#dot.className = "scroll-pulse";
    this.#dot.setAttribute("aria-hidden", "true");
    parent.append(this.#dot);
  }

  scrolled(): void {
    this.#left = FRAMES;
    this.#frame ??= requestAnimationFrame(this.#beat);
  }

  #beat = (): void => {
    this.#on = !this.#on;
    this.#dot.style.transform = this.#on ? "translateX(1px)" : "none";
    this.#frame = --this.#left > 0 ? requestAnimationFrame(this.#beat) : undefined;
  };

  dispose(): void {
    if (this.#frame !== undefined) cancelAnimationFrame(this.#frame);
    this.#dot.remove();
  }
}
