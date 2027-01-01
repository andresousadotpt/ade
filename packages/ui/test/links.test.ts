import { describe, expect, it } from "vitest";
import { mayOpen } from "../../../apps/desktop/src/links.ts";
import { codeParts, readLink, shortPath, showCommand } from "../src/links.ts";

describe("links", () => {
  it("are opened as they are shown", () => {
    const link = readLink("https://Login.Example.com/device?a=1&b=ü#x")!;
    expect(link).toEqual({ href: "https://login.example.com/device?a=1&b=%C3%BC#x", host: "login.example.com", rest: "/device?a=1&b=%C3%BC#x", unusual: false });
    expect(mayOpen(link.href)).toBe(true);
    // The shell refuses every other way to write it.
    expect(mayOpen("https://Login.Example.com/device")).toBe(false);
    expect(mayOpen("https://example.com/\u202Egpj")).toBe(false);
  });

  it("show look-alike letters and ports", () => {
    expect(readLink("https://ex\u0430mple.com:8443/")).toMatchObject({ host: "xn--exmple-4nf.com:8443", unusual: true });
    expect(mayOpen("https://ex\u0430mple.com/")).toBe(false);
  });

  it("must be https, without a name or password", () => {
    const bad = [
      "http://example.com/", "file:///etc/passwd", "javascript:alert(1)", "data:text/html,x", "app://ade/", "ssh://example.com/",
      "https://example.com@evil.example/", "https://user:secret@example.com/", "https://", "example.com", "", " ", `https://example.com/${"x".repeat(9_000)}`,
    ];
    for (const address of bad) expect([address, readLink(address), mayOpen(address)]).toEqual([address, undefined, false]);
    for (const address of [undefined, null, 5, {}, ["https://example.com/"], new URL("https://example.com/")]) expect(mayOpen(address)).toBe(false);
  });
});

describe("codeParts", () => {
  it("finds one-time codes and loses nothing", () => {
    const codes = (text: string) => {
      const parts = codeParts(text);
      expect(parts.map((p) => p.text).join("")).toBe(text);
      return parts.filter((p) => p.code).map((p) => p.text);
    };
    expect(codes("Open the page and enter ABCD-1234.")).toEqual(["ABCD-1234"]);
    expect(codes("Code: 482913\nIt ends in 15 minutes")).toEqual(["482913"]);
    expect(codes("Nothing to see HERE, or in 2026")).toEqual([]);
    expect(codes("")).toEqual([]);
  });
});

describe("showCommand", () => {
  it("shows where each argument begins and ends", () => {
    expect(showCommand(["/bin/agent", "auth", "--name=x", "two words", "it's", "", "a;b"])).toBe(`/bin/agent auth --name=x 'two words' 'it'\\''s' '' 'a;b'`);
  });
});

describe("shortPath", () => {
  it("leaves out the home folder", () => {
    expect(shortPath("/Users/someone/work/app")).toBe("~/work/app");
    expect(shortPath("/home/someone")).toBe("~");
    expect(shortPath("/srv/app")).toBe("/srv/app");
    expect(shortPath("/Users/someone/a\u202Eb")).toBe("~/a<U+202E>b");
  });
});
