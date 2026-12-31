import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import { Markdown } from "../src/markdown.tsx";

const html = (text: string) => renderToStaticMarkup(<Markdown text={text} />);

describe("Markdown", () => {
  it("shows HTML from a message as text", () => {
    const out = html('Hi <img src=x onerror=alert(1)> there\n\n<script>alert(1)</script>\n\n[a](javascript:alert(1)) ![b](https://example.com/x.png)');
    expect(out).not.toMatch(/<(img|script|a)\b/);
    expect(out).toContain("&lt;script&gt;alert(1)&lt;/script&gt;");
  });

  it("does not escape text twice", () => {
    expect(html("a & b < c \\* `x && y` &amp;")).toContain("<p>a &amp; b &lt; c * <code>x &amp;&amp; y</code>");
  });

  it("draws the usual parts", () => {
    const out = html("# Title\n\n3. **three**\n4. *four*\n\n- [x] done\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\n```ts\nconst a = 1\n```\n\n> quote");
    for (const part of ['<p class="h1">Title</p>', '<ol start="3">', "<strong>three</strong>", "checked", "<td>1</td>", "<code>const a = 1</code>", "<blockquote>"]) {
      expect(out).toContain(part);
    }
  });
});
