import { describe, expect, it } from "vitest";
import { serveCommand } from "../src/links.ts";
import { qrCode } from "../src/qr.ts";

const fingerprint = async (text: string) =>
  [...new Uint8Array(await crypto.subtle.digest("SHA-256", new TextEncoder().encode(text)))].slice(0, 8).map((byte) => byte.toString(16).padStart(2, "0")).join("");
const picture = (text: string) => qrCode(text)!.map((row) => row.map((dark) => (dark ? "#" : ".")).join(""));

describe("the QR code", () => {
  it("is the one that scanners read", async () => {
    // macOS read all of these pictures back as the same text when this was written. They cover versions 1, 3, 6, 7 and 10.
    const made = await Promise.all([14, 40, 100, 120, 200].map(async (length) => {
      const rows = picture(`https://computer.example.ts.net/${"abcDEF123-".repeat(30)}`.slice(0, length));
      return [rows.length, await fingerprint(rows.join("\n"))];
    }));
    expect(made).toMatchInlineSnapshot(`
      [
        [
          21,
          "6b015da50346f173",
        ],
        [
          29,
          "7a95ede1d34c6085",
        ],
        [
          41,
          "2cc1124777446be8",
        ],
        [
          45,
          "4b786061584d7daf",
        ],
        [
          57,
          "fb086539587f0b91",
        ],
      ]
    `);
  });

  it("has its three corners, and its size", () => {
    const rows = picture("https://computer.example.ts.net");
    expect(rows.length).toBe(29);
    for (const row of [rows[0]!, rows[6]!]) expect([row.slice(0, 8), row.slice(-8)]).toEqual(["#######.", ".#######"]);
    expect(rows.at(-1)!.slice(0, 8)).toBe("#######.");
  });

  it("is not made for a text that is too long", () => {
    expect(qrCode("x".repeat(213))).toBeDefined();
    expect(qrCode("x".repeat(214))).toBeUndefined();
    expect(qrCode("é".repeat(107))).toBeUndefined();
  });
});

describe("the command for Tailscale Serve", () => {
  it("is for https addresses only", () => {
    expect(serveCommand("https://computer.example.ts.net", 7422)).toBe("tailscale serve --bg --https=443 http://127.0.0.1:7422");
    expect(serveCommand("https://computer.example.ts.net:8443", 7422)).toBe("tailscale serve --bg --https=8443 http://127.0.0.1:7422");
    for (const address of ["http://localhost:7422", "https://a/b; rm", "https://a:1; rm"]) expect(serveCommand(address, 7422)).toBeUndefined();
  });
});
