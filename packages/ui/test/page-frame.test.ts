import { describe, expect, it } from "vitest";
import { isStill } from "../src/page-clean.ts";
import { isWrong, pageDocument, type Look } from "../src/page-frame.ts";

// What needs a browser is in the app suites `pages` and `page-attacks`.

const LOOK: Look = { scheme: "dark", colours: { text: "#fff", "series-1": "#338ced" } };

describe("the frame of a page", () => {
  it("has its policy before anything of the agent", () => {
    const whole = pageDocument("<body><p>Words</p></body>", LOOK);
    expect(whole.indexOf("Content-Security-Policy")).toBeLessThan(whole.indexOf("<style>"));
    expect(whole).toContain(`content="default-src 'none'; style-src 'unsafe-inline'; img-src data:"`);
    expect(whole.endsWith("</head><body><p>Words</p></body></html>")).toBe(true);
    expect(whole).toContain("--series-1:#338ced;");
    expect(whole).toContain("color-scheme:dark;");
  });

  it("doesn't show what the server would refuse", () => {
    for (const html of ["<script>1</script>", "x<LINK rel=preconnect>", "<svg><a\nhref=x>", "<a/>", "<iframe", "<form\faction=x>", "<svg><animateMotion>", "<!--<meta >-->", "<img attributionSrc=x>", "<template shadowrootmode=open>", "<math>"]) expect(isWrong(html), html).toBe(true);
    for (const html of ["5 < 6", "<article>", "<abbr>", "<b>a</b>", "</a>", "<video-list>", "<settings>"]) expect(isWrong(html), html).toBe(false);
  });

  it("shows only pictures that stand still, whatever they are called", () => {
    const picture = (type: string, bytes: string) => `data:image/${type};base64,${btoa(bytes)}`;
    const png = "\x89PNG\r\n\x1A\n....IHDR";
    for (const address of [picture("png", png), picture("jpeg", "\xFF\xD8\xFF..."), picture("webp", "RIFF....WEBPVP8 ")]) expect(isStill(address), address).toBe(true);
    for (const address of [
      picture("png", `${png}....acTL`), picture("webp", "RIFF....WEBPVP8X....ANIM"), picture("gif", "GIF89a"), picture("png", "GIF89a"), picture("svg+xml", "<svg>"),
      "data:image/svg+xml,%3Csvg%3E", "data:image/png,GIF89a", "data:text/html;base64,eA==", "https://example.com/a.png", "data:image/png;base64,=", "",
    ]) expect(isStill(address), address).toBe(false);
  });
});
